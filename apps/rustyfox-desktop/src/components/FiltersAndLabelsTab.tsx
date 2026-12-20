import { useEffect, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Eye,
  Filter,
  Play,
  Plus,
  Tag,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "../api";
import type {
  Account,
  FilterAction,
  FilterCondition,
  FilterField,
  FilterMatchMode,
  FilterOp,
  FilterRule,
  FilterRunReport,
  Folder,
  LabelWithCounts,
} from "../types";

interface FiltersAndLabelsTabProps {
  accounts: Account[];
  folders: Folder[];
  labels: LabelWithCounts[];
  onDataChanged: () => void;
  onJumpToLabel: (labelName: string) => void;
}

const LABEL_SWATCHES = [
  "#2563eb",
  "#0891b2",
  "#16a34a",
  "#65a30d",
  "#d97706",
  "#ea580c",
  "#dc2626",
  "#db2777",
  "#64748b",
];

const FIELD_LABELS: Record<FilterField, string> = {
  from: "发件人",
  to: "收件人/抄送",
  subject: "主题",
  body: "正文关键字",
  has_attachment: "是否含附件",
  account: "所属账户",
  size_kb: "邮件大小 (KB)",
};

const OP_LABELS: Record<FilterOp, string> = {
  contains: "包含",
  not_contains: "不包含",
  equals: "等于",
  starts_with: "开头为",
  ends_with: "结尾为",
  is_true: "为是",
  is_false: "为否",
  greater_than: "大于",
  less_than: "小于",
};

function describeAction(a: FilterAction, folders: Folder[]): string {
  switch (a.type) {
    case "mark_read":
      return "标为已读";
    case "mark_unread":
      return "标为未读";
    case "star":
      return "加星标";
    case "add_label":
      return `贴标签「${a.label_name}」`;
    case "move_to_folder": {
      const f = folders.find((x) => x.id === a.folder_id);
      return `移至「${f ? f.display_name : a.folder_id}」`;
    }
    case "archive":
      return "归档";
    case "move_to_trash":
      return "移至已删除";
    case "move_to_junk":
      return "移至垃圾邮件";
  }
}

export function FiltersAndLabelsTab({
  accounts,
  folders,
  labels,
  onDataChanged,
  onJumpToLabel,
}: FiltersAndLabelsTabProps) {
  const [subView, setSubView] = useState<"filters" | "labels">("filters");

  // Labels state
  const [editLabelId, setEditLabelId] = useState<string | null>(null);
  const [labelName, setLabelName] = useState("");
  const [labelColor, setLabelColor] = useState(LABEL_SWATCHES[0]);

  // Filters state
  const [filters, setFilters] = useState<FilterRule[]>([]);
  const [editingRuleId, setEditingRuleId] = useState<string | null>(null);
  const [ruleName, setRuleName] = useState("");
  const [ruleEnabled, setRuleEnabled] = useState(true);
  const [matchMode, setMatchMode] = useState<FilterMatchMode>("all");
  const [ruleAccountId, setRuleAccountId] = useState<string>("");
  const [stopProcessing, setStopProcessing] = useState(false);
  const [conditions, setConditions] = useState<FilterCondition[]>([
    { field: "subject", op: "contains", value: "" },
  ]);
  const [actions, setActions] = useState<FilterAction[]>([
    { type: "add_label", label_name: labels[0]?.name ?? "重要" },
  ]);

  // Manual execution / dry-run state
  const [targetFolderId, setTargetFolderId] = useState<string>(() => folders[0]?.id ?? "");
  const [runReport, setRunReport] = useState<FilterRunReport | null>(null);
  const [busy, setBusy] = useState(false);

  const loadFilters = async () => {
    try {
      const list = await api.listFilters();
      setFilters(list);
    } catch (err) {
      toast.error(`加载过滤规则失败：${String(err)}`);
    }
  };

  useEffect(() => {
    void loadFilters();
  }, []);

  useEffect(() => {
    if (!targetFolderId && folders.length > 0) {
      const inbox = folders.find((f) => f.role === "inbox") ?? folders[0];
      setTargetFolderId(inbox.id);
    }
  }, [folders, targetFolderId]);

  const resetRuleEditor = () => {
    setEditingRuleId(null);
    setRuleName("");
    setRuleEnabled(true);
    setMatchMode("all");
    setRuleAccountId("");
    setStopProcessing(false);
    setConditions([{ field: "subject", op: "contains", value: "" }]);
    setActions([{ type: "add_label", label_name: labels[0]?.name ?? "财务发票" }]);
  };

  const loadRuleIntoEditor = (r: FilterRule) => {
    setEditingRuleId(r.id);
    setRuleName(r.name);
    setRuleEnabled(r.enabled);
    setMatchMode(r.match_mode);
    setRuleAccountId(r.account_id ?? "");
    setStopProcessing(r.stop_processing);
    setConditions(r.conditions.length > 0 ? r.conditions : [{ field: "subject", op: "contains", value: "" }]);
    setActions(r.actions.length > 0 ? r.actions : [{ type: "mark_read" }]);
  };

  const handleSaveLabel = async () => {
    if (!labelName.trim()) {
      toast.error("请输入标签名称");
      return;
    }
    setBusy(true);
    try {
      await api.upsertLabel(editLabelId, labelName.trim(), labelColor);
      toast.success(editLabelId ? "标签已更新" : "标签已创建");
      setEditLabelId(null);
      setLabelName("");
      onDataChanged();
    } catch (err) {
      toast.error(`保存标签失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteLabel = async (id: string, name: string) => {
    setBusy(true);
    try {
      await api.deleteLabel(id);
      toast.success(`已删除标签「${name}」`);
      onDataChanged();
    } catch (err) {
      toast.error(`删除标签失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleSaveRule = async () => {
    if (!ruleName.trim()) {
      toast.error("请填写规则名称");
      return;
    }
    setBusy(true);
    try {
      await api.upsertFilter({
        id: editingRuleId,
        name: ruleName.trim(),
        enabled: ruleEnabled,
        match_mode: matchMode,
        account_id: ruleAccountId || null,
        conditions,
        actions,
        stop_processing: stopProcessing,
      });
      toast.success(editingRuleId ? "过滤规则已更新" : "过滤规则已新建");
      resetRuleEditor();
      await loadFilters();
    } catch (err) {
      toast.error(`保存规则失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleToggleRule = async (r: FilterRule) => {
    try {
      await api.upsertFilter({ ...r, enabled: !r.enabled });
      await loadFilters();
    } catch (err) {
      toast.error(`切换规则状态失败：${String(err)}`);
    }
  };

  const handleMoveRule = async (index: number, delta: -1 | 1) => {
    const nextIdx = index + delta;
    if (nextIdx < 0 || nextIdx >= filters.length) return;
    const copy = [...filters];
    const [item] = copy.splice(index, 1);
    copy.splice(nextIdx, 0, item);
    try {
      await api.reorderFilters(copy.map((f) => f.id));
      await loadFilters();
    } catch (err) {
      toast.error(`调整优先级失败：${String(err)}`);
    }
  };

  const handleDeleteRule = async (id: string) => {
    try {
      await api.deleteFilter(id);
      if (editingRuleId === id) resetRuleEditor();
      toast.success("已删除规则");
      await loadFilters();
    } catch (err) {
      toast.error(`删除规则失败：${String(err)}`);
    }
  };

  const handleRunFilters = async (dryRun: boolean) => {
    if (!targetFolderId) {
      toast.error("请先选择目标文件夹");
      return;
    }
    setBusy(true);
    try {
      const report = await api.runFiltersOnFolder(targetFolderId, null, dryRun);
      setRunReport(report);
      if (dryRun) {
        toast.info(`试运行完成：扫描 ${report.scanned} 封，预计命中 ${report.matched} 封（未修改数据）`);
      } else {
        toast.success(`规则执行完成：扫描 ${report.scanned} 封，已处理 ${report.matched} 封`);
        onDataChanged();
      }
    } catch (err) {
      toast.error(`执行规则失败：${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Filter size={15} strokeWidth={1.75} />
          <span>过滤器（邮件规则）与标签管理</span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            type="button"
            className={`rf-btn-secondary${subView === "filters" ? " active" : ""}`}
            onClick={() => setSubView("filters")}
          >
            <Filter size={13} />
            <span>邮件过滤器 ({filters.length})</span>
          </button>
          <button
            type="button"
            className={`rf-btn-secondary${subView === "labels" ? " active" : ""}`}
            onClick={() => setSubView("labels")}
          >
            <Tag size={13} />
            <span>彩色标签 ({labels.length})</span>
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {subView === "labels" ? (
          <div className="rf-page-grid">
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{editLabelId ? "编辑标签" : "新建彩色标签"}</span>
                {editLabelId && (
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    onClick={() => {
                      setEditLabelId(null);
                      setLabelName("");
                    }}
                  >
                    取消编辑
                  </button>
                )}
              </div>
              <div className="rf-field">
                <label>标签名称（同时支持搜索栏 label:标签名 检索）</label>
                <input
                  className="rf-input"
                  value={labelName}
                  onChange={(e) => setLabelName(e.target.value)}
                  placeholder="例如：财务发票、待跟进、客户合同"
                />
              </div>
              <div className="rf-field">
                <label>标签色值</label>
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  {LABEL_SWATCHES.map((hex) => (
                    <button
                      key={hex}
                      type="button"
                      className={`rf-swatch${labelColor === hex ? " active" : ""}`}
                      style={{ background: hex }}
                      onClick={() => setLabelColor(hex)}
                      aria-label={`选择颜色 ${hex}`}
                    />
                  ))}
                  <input
                    className="rf-input mono"
                    style={{ width: 96, height: 26 }}
                    value={labelColor}
                    onChange={(e) => setLabelColor(e.target.value)}
                  />
                </div>
              </div>
              <div>
                <span className="rf-label-pill" style={{ ["--lbl-color" as string]: labelColor }}>
                  <span className="rf-label-dot" style={{ width: 6, height: 6, background: labelColor }} />
                  <span>{labelName.trim() || "标签预览"}</span>
                </span>
              </div>
              <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleSaveLabel()}>
                {editLabelId ? "更新标签" : "创建标签"}
              </button>
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>全部标签（共 {labels.length} 个）</span>
              </div>
              {labels.length === 0 ? (
                <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>暂无自定义标签</div>
              ) : (
                labels.map((l) => (
                  <div key={l.id} className="rf-rule-row" style={{ flexDirection: "row", alignItems: "center", justifyContent: "space-between" }}>
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <button
                        type="button"
                        className="rf-label-pill"
                        style={{ ["--lbl-color" as string]: l.color }}
                        onClick={() => onJumpToLabel(l.name)}
                      >
                        <span className="rf-label-dot" style={{ width: 6, height: 6, background: l.color }} />
                        <span>{l.name}</span>
                      </button>
                      <span className="mono tabular" style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                        {l.total_count} 封（未读 {l.unread_count}）
                      </span>
                    </div>
                    <div style={{ display: "flex", gap: 4 }}>
                      <button
                        type="button"
                        className="rf-btn-secondary"
                        onClick={() => {
                          setEditLabelId(l.id);
                          setLabelName(l.name);
                          setLabelColor(l.color);
                        }}
                      >
                        编辑
                      </button>
                      <button
                        type="button"
                        className="rf-btn-danger"
                        onClick={() => void handleDeleteLabel(l.id, l.name)}
                      >
                        删除
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>
          </div>
        ) : (
          <div className="rf-page-stack">
            {/* Manual execution & Dry-run preview bar */}
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>对指定文件夹手动运行（IMAP 增量同步收信时也会自动按优先级执行）</span>
              </div>
              <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
                <select
                  className="rf-input"
                  style={{ minWidth: 240 }}
                  value={targetFolderId}
                  onChange={(e) => setTargetFolderId(e.target.value)}
                >
                  {folders.map((f) => {
                    const acct = accounts.find((a) => a.id === f.account_id);
                    return (
                      <option key={f.id} value={f.id}>
                        {acct?.display_name ?? f.account_id} / {f.display_name}
                      </option>
                    );
                  })}
                </select>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleRunFilters(true)}>
                  <Eye size={13} />
                  <span>试运行预览命中数</span>
                </button>
                <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleRunFilters(false)}>
                  <Play size={13} />
                  <span>立即执行已启用规则</span>
                </button>
              </div>
              {runReport && (
                <div style={{ marginTop: 4 }}>
                  <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)", marginBottom: 6 }}>
                    [{runReport.dry_run ? "试运行预览" : "已正式执行"}] 扫描 {runReport.scanned} 封 · 命中 {runReport.matched} 封
                  </div>
                  {runReport.previews.length > 0 && (
                    <table className="rf-audit-table">
                      <thead>
                        <tr>
                          <th>主题</th>
                          <th>发件人</th>
                          <th>命中规则</th>
                          <th>执行动作</th>
                        </tr>
                      </thead>
                      <tbody>
                        {runReport.previews.map((p) => (
                          <tr key={p.message_id}>
                            <td>{p.subject}</td>
                            <td>{p.from_addr}</td>
                            <td>{p.matched_rules.join(", ")}</td>
                            <td>{p.actions_summary.join(" · ")}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}
                </div>
              )}
            </div>

            <div className="rf-page-grid">
              {/* Ordered Filter Rules List */}
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>已配置规则（按优先级从上到下执行）</span>
                  <button type="button" className="rf-btn-secondary" onClick={resetRuleEditor}>
                    <Plus size={12} />
                    <span>新建规则</span>
                  </button>
                </div>
                {filters.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>暂无过滤规则</div>
                ) : (
                  filters.map((r, idx) => (
                    <div key={r.id} className="rf-rule-row">
                      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 6 }}>
                        <label style={{ display: "inline-flex", alignItems: "center", gap: 6, fontWeight: 600 }}>
                          <input type="checkbox" checked={r.enabled} onChange={() => void handleToggleRule(r)} />
                          <span>{r.name}</span>
                        </label>
                        <div style={{ display: "flex", gap: 2 }}>
                          <button type="button" className="rf-icon-btn" onClick={() => void handleMoveRule(idx, -1)} title="上移优先级" disabled={idx === 0}>
                            <ArrowUp size={12} />
                          </button>
                          <button type="button" className="rf-icon-btn" onClick={() => void handleMoveRule(idx, 1)} title="下移优先级" disabled={idx === filters.length - 1}>
                            <ArrowDown size={12} />
                          </button>
                          <button type="button" className="rf-btn-secondary" onClick={() => loadRuleIntoEditor(r)}>
                            编辑
                          </button>
                          <button type="button" className="rf-icon-btn" onClick={() => void handleDeleteRule(r.id)} title="删除规则">
                            <Trash2 size={12} />
                          </button>
                        </div>
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                        条件（{r.match_mode === "all" ? "满足全部" : "满足任一"}）：
                        {r.conditions.map((c) => `${FIELD_LABELS[c.field]} ${OP_LABELS[c.op]} ${c.value}`).join(" ; ")}
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                        动作：{r.actions.map((a) => describeAction(a, folders)).join(" · ")}
                        {r.stop_processing ? " · [命中后停止后续规则]" : ""}
                      </div>
                    </div>
                  ))
                )}
              </div>

              {/* Filter Rule Editor */}
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>{editingRuleId ? "编辑过滤规则" : "新建过滤规则"}</span>
                </div>
                <div className="rf-field">
                  <label>规则名称</label>
                  <input
                    className="rf-input"
                    value={ruleName}
                    onChange={(e) => setRuleName(e.target.value)}
                    placeholder="例如：财务发票自动贴标"
                  />
                </div>
                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
                  <div className="rf-field">
                    <label>匹配逻辑</label>
                    <select className="rf-input" value={matchMode} onChange={(e) => setMatchMode(e.target.value as FilterMatchMode)}>
                      <option value="all">满足全部条件（且）</option>
                      <option value="any">满足任一条件（或）</option>
                    </select>
                  </div>
                  <div className="rf-field">
                    <label>作用账户</label>
                    <select className="rf-input" value={ruleAccountId} onChange={(e) => setRuleAccountId(e.target.value)}>
                      <option value="">全部账户</option>
                      {accounts.map((a) => (
                        <option key={a.id} value={a.id}>
                          {a.display_name} ({a.email})
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                {/* Conditions */}
                <div className="rf-field">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <label>匹配条件</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => setConditions((prev) => [...prev, { field: "from", op: "contains", value: "" }])}
                    >
                      <Plus size={11} />
                      <span>添加条件</span>
                    </button>
                  </div>
                  {conditions.map((cond, idx) => (
                    <div key={idx} style={{ display: "grid", gridTemplateColumns: "110px 92px 1fr 26px", gap: 4, marginTop: 4 }}>
                      <select
                        className="rf-input"
                        value={cond.field}
                        onChange={(e) => {
                          const nextField = e.target.value as FilterField;
                          setConditions((prev) =>
                            prev.map((c, i) =>
                              i === idx
                                ? {
                                    ...c,
                                    field: nextField,
                                    op:
                                      nextField === "has_attachment"
                                        ? "is_true"
                                        : nextField === "size_kb"
                                          ? "greater_than"
                                          : c.op === "is_true" ||
                                              c.op === "is_false" ||
                                              c.op === "greater_than" ||
                                              c.op === "less_than"
                                            ? "contains"
                                            : c.op,
                                  }
                                : c,
                            ),
                          );
                        }}
                      >
                        {(Object.keys(FIELD_LABELS) as FilterField[]).map((k) => (
                          <option key={k} value={k}>
                            {FIELD_LABELS[k]}
                          </option>
                        ))}
                      </select>
                      <select
                        className="rf-input"
                        value={cond.op}
                        onChange={(e) =>
                          setConditions((prev) =>
                            prev.map((c, i) => (i === idx ? { ...c, op: e.target.value as FilterOp } : c)),
                          )
                        }
                      >
                        {cond.field === "has_attachment" ? (
                          <>
                            <option value="is_true">为是</option>
                            <option value="is_false">为否</option>
                          </>
                        ) : cond.field === "size_kb" ? (
                          <>
                            <option value="greater_than">大于</option>
                            <option value="less_than">小于</option>
                            <option value="equals">等于</option>
                          </>
                        ) : (
                          <>
                            <option value="contains">包含</option>
                            <option value="not_contains">不包含</option>
                            <option value="equals">等于</option>
                            <option value="starts_with">开头为</option>
                            <option value="ends_with">结尾为</option>
                          </>
                        )}
                      </select>
                      <input
                        className="rf-input"
                        type={cond.field === "size_kb" ? "number" : "text"}
                        min={cond.field === "size_kb" ? 0 : undefined}
                        disabled={cond.field === "has_attachment"}
                        value={cond.value}
                        placeholder={
                          cond.field === "has_attachment"
                            ? "无需填写"
                            : cond.field === "size_kb"
                              ? "体积阈值 (KB)，例如 500"
                              : "关键字或邮箱"
                        }
                        onChange={(e) =>
                          setConditions((prev) =>
                            prev.map((c, i) => (i === idx ? { ...c, value: e.target.value } : c)),
                          )
                        }
                      />
                      <button
                        type="button"
                        className="rf-icon-btn"
                        disabled={conditions.length <= 1}
                        onClick={() => setConditions((prev) => prev.filter((_, i) => i !== idx))}
                      >
                        <Trash2 size={12} />
                      </button>
                    </div>
                  ))}
                </div>

                {/* Actions */}
                <div className="rf-field">
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <label>执行动作</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => setActions((prev) => [...prev, { type: "mark_read" }])}
                    >
                      <Plus size={11} />
                      <span>添加动作</span>
                    </button>
                  </div>
                  {actions.map((act, idx) => (
                    <div key={idx} style={{ display: "grid", gridTemplateColumns: "140px 1fr 26px", gap: 4, marginTop: 4 }}>
                      <select
                        className="rf-input"
                        value={act.type}
                        onChange={(e) => {
                          const t = e.target.value as FilterAction["type"];
                          let nextAct: FilterAction;
                          if (t === "add_label") nextAct = { type: "add_label", label_name: labels[0]?.name ?? "重要" };
                          else if (t === "move_to_folder") nextAct = { type: "move_to_folder", folder_id: folders[0]?.id ?? "" };
                          else nextAct = { type: t } as FilterAction;
                          setActions((prev) => prev.map((a, i) => (i === idx ? nextAct : a)));
                        }}
                      >
                        <option value="mark_read">标为已读</option>
                        <option value="mark_unread">标为未读</option>
                        <option value="star">加星标</option>
                        <option value="add_label">添加标签</option>
                        <option value="move_to_folder">移动到文件夹</option>
                        <option value="archive">归档</option>
                        <option value="move_to_trash">移至已删除</option>
                        <option value="move_to_junk">移至垃圾邮件</option>
                      </select>

                      {act.type === "add_label" ? (
                        <input
                          className="rf-input"
                          list="rf-label-options"
                          value={act.label_name}
                          onChange={(e) =>
                            setActions((prev) =>
                              prev.map((a, i) => (i === idx ? { type: "add_label", label_name: e.target.value } : a)),
                            )
                          }
                          placeholder="输入或选择标签名"
                        />
                      ) : act.type === "move_to_folder" ? (
                        <select
                          className="rf-input"
                          value={act.folder_id}
                          onChange={(e) =>
                            setActions((prev) =>
                              prev.map((a, i) => (i === idx ? { type: "move_to_folder", folder_id: e.target.value } : a)),
                            )
                          }
                        >
                          {folders.map((f) => (
                            <option key={f.id} value={f.id}>
                              {f.display_name} ({f.imap_name})
                            </option>
                          ))}
                        </select>
                      ) : (
                        <div style={{ display: "flex", alignItems: "center", fontSize: 11.5, color: "var(--ink-tertiary)", paddingLeft: 6 }}>
                          无附加参数
                        </div>
                      )}

                      <button
                        type="button"
                        className="rf-icon-btn"
                        disabled={actions.length <= 1}
                        onClick={() => setActions((prev) => prev.filter((_, i) => i !== idx))}
                      >
                        <Trash2 size={12} />
                      </button>
                    </div>
                  ))}
                  <datalist id="rf-label-options">
                    {labels.map((l) => (
                      <option key={l.id} value={l.name} />
                    ))}
                  </datalist>
                </div>

                <label className="rf-toggle-row">
                  <span>命中此规则后停止执行后续规则</span>
                  <input type="checkbox" checked={stopProcessing} onChange={(e) => setStopProcessing(e.target.checked)} />
                </label>

                <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleSaveRule()}>
                  {editingRuleId ? "更新过滤规则" : "保存过滤规则"}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
