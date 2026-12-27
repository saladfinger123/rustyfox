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
import { localizeFolderName, useI18n, type I18nKey, type TranslateFn } from "../i18n";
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
  ResolvedLanguage,
} from "../types";
import { ConfirmDialog } from "./ConfirmDialog";

interface FiltersAndLabelsTabProps {
  accounts: Account[];
  folders: Folder[];
  labels: LabelWithCounts[];
  initialFilterActionLabel?: { labelName: string; seq: number } | null;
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

const FIELD_LABEL_KEYS: Record<FilterField, I18nKey> = {
  from: "filters.fieldFrom",
  to: "filters.fieldTo",
  subject: "filters.fieldSubject",
  body: "filters.fieldBody",
  has_attachment: "filters.fieldHasAttachment",
  account: "filters.fieldAccount",
  size_kb: "filters.fieldSizeKb",
};

const OP_LABEL_KEYS: Record<FilterOp, I18nKey> = {
  contains: "filters.opContains",
  not_contains: "filters.opNotContains",
  equals: "filters.opEquals",
  starts_with: "filters.opStartsWith",
  ends_with: "filters.opEndsWith",
  is_true: "filters.opIsTrue",
  is_false: "filters.opIsFalse",
  greater_than: "filters.opGreaterThan",
  less_than: "filters.opLessThan",
};

function describeAction(
  a: FilterAction,
  folders: Folder[],
  t: TranslateFn,
  lang: ResolvedLanguage,
): string {
  switch (a.type) {
    case "mark_read":
      return t("ctx.markRead");
    case "mark_unread":
      return t("ctx.markUnread");
    case "star":
      return t("ctx.star");
    case "add_label":
      return t("filters.actAddLabel", { name: a.label_name });
    case "move_to_folder": {
      const f = folders.find((x) => x.id === a.folder_id);
      const fname = f ? localizeFolderName(f.role, f.display_name, lang) : a.folder_id;
      return t("filters.actMoveToFolder", { name: fname });
    }
    case "archive":
      return t("ctx.archive");
    case "move_to_trash":
      return t("ctx.moveToTrash");
    case "move_to_junk":
      return t("filters.actMoveToJunk");
  }
}

export function FiltersAndLabelsTab({
  accounts,
  folders,
  labels,
  initialFilterActionLabel = null,
  onDataChanged,
  onJumpToLabel,
}: FiltersAndLabelsTabProps) {
  const { t, lang } = useI18n();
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
    { type: "add_label", label_name: labels[0]?.name ?? t("filters.defaultImportantLabel") },
  ]);

  // Manual execution / dry-run state
  const [targetFolderId, setTargetFolderId] = useState<string>(() => folders[0]?.id ?? "");
  const [runReport, setRunReport] = useState<FilterRunReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteLabelTarget, setDeleteLabelTarget] = useState<{ id: string; name: string } | null>(null);
  const [deleteRuleTarget, setDeleteRuleTarget] = useState<FilterRule | null>(null);

  const loadFilters = async () => {
    try {
      const list = await api.listFilters();
      setFilters(list);
    } catch (err) {
      toast.error(t("filters.loadFailed", { err: String(err) }));
    }
  };

  useEffect(() => {
    void loadFilters();
  }, []);

  useEffect(() => {
    if (!initialFilterActionLabel) return;
    setSubView("filters");
    setEditingRuleId(null);
    setRuleName(initialFilterActionLabel.labelName);
    setRuleEnabled(true);
    setMatchMode("all");
    setRuleAccountId("");
    setStopProcessing(false);
    setConditions([{ field: "subject", op: "contains", value: "" }]);
    setActions([{ type: "add_label", label_name: initialFilterActionLabel.labelName }]);
  }, [initialFilterActionLabel]);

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
    setActions([{ type: "add_label", label_name: labels[0]?.name ?? t("filters.defaultImportantLabel") }]);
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
      toast.error(t("filters.needLabelName"));
      return;
    }
    const cleanHex = labelColor.trim();
    if (!/^#[0-9a-fA-F]{6}$/.test(cleanHex)) {
      toast.error(t("filters.invalidColorHex"));
      return;
    }
    setBusy(true);
    try {
      await api.upsertLabel(editLabelId, labelName.trim(), cleanHex);
      toast.success(editLabelId ? t("filters.labelUpdated") : t("filters.labelCreated"));
      setEditLabelId(null);
      setLabelName("");
      onDataChanged();
    } catch (err) {
      toast.error(t("filters.saveLabelFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteLabel = async (id: string, name: string) => {
    setBusy(true);
    try {
      await api.deleteLabel(id);
      if (editLabelId === id) {
        setEditLabelId(null);
        setLabelName("");
      }
      toast.success(t("filters.labelDeleted", { name }));
      onDataChanged();
    } catch (err) {
      toast.error(t("filters.deleteLabelFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleSaveRule = async () => {
    if (!ruleName.trim()) {
      toast.error(t("filters.needRuleName"));
      return;
    }
    for (const cond of conditions) {
      if (cond.field === "has_attachment") continue;
      if (cond.field === "size_kb") {
        if (!/^\d+$/.test(cond.value.trim())) {
          toast.error(t("filters.invalidSizeKb"));
          return;
        }
        continue;
      }
      if (!cond.value.trim()) {
        toast.error(t("filters.emptyConditionValue"));
        return;
      }
    }
    for (const act of actions) {
      if (act.type === "add_label" && !act.label_name.trim()) {
        toast.error(t("filters.emptyActionParam"));
        return;
      }
      if (act.type === "move_to_folder" && !act.folder_id.trim()) {
        toast.error(t("filters.emptyActionParam"));
        return;
      }
    }
    setBusy(true);
    try {
      await api.upsertFilter({
        id: editingRuleId,
        name: ruleName.trim(),
        enabled: ruleEnabled,
        match_mode: matchMode,
        account_id: ruleAccountId || null,
        conditions: conditions.map((c) => ({ ...c, value: c.value.trim() })),
        actions: actions.map((a) =>
          a.type === "add_label" ? { type: "add_label", label_name: a.label_name.trim() } : a,
        ),
        stop_processing: stopProcessing,
      });
      toast.success(editingRuleId ? t("filters.ruleUpdated") : t("filters.ruleCreated"));
      resetRuleEditor();
      await loadFilters();
    } catch (err) {
      toast.error(t("filters.saveRuleFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleRule = async (r: FilterRule) => {
    setBusy(true);
    try {
      await api.upsertFilter({ ...r, enabled: !r.enabled });
      await loadFilters();
    } catch (err) {
      toast.error(t("filters.toggleRuleFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleMoveRule = async (index: number, delta: -1 | 1) => {
    const nextIdx = index + delta;
    if (nextIdx < 0 || nextIdx >= filters.length) return;
    const copy = [...filters];
    const [item] = copy.splice(index, 1);
    copy.splice(nextIdx, 0, item);
    setBusy(true);
    try {
      await api.reorderFilters(copy.map((f) => f.id));
      await loadFilters();
    } catch (err) {
      toast.error(t("filters.reorderFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteRule = async (id: string) => {
    setBusy(true);
    try {
      await api.deleteFilter(id);
      if (editingRuleId === id) resetRuleEditor();
      toast.success(t("filters.ruleDeleted"));
      await loadFilters();
    } catch (err) {
      toast.error(t("filters.deleteRuleFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  const handleRunFilters = async (dryRun: boolean) => {
    if (!targetFolderId) {
      toast.error(t("filters.needTargetFolder"));
      return;
    }
    setBusy(true);
    try {
      const report = await api.runFiltersOnFolder(targetFolderId, null, dryRun);
      setRunReport(report);
      if (dryRun) {
        toast.info(
          t("filters.dryRunDone", { scanned: report.scanned, matched: report.matched }),
        );
      } else {
        toast.success(t("filters.runDone", { scanned: report.scanned, matched: report.matched }));
        onDataChanged();
      }
    } catch (err) {
      toast.error(t("filters.runFailed", { err: String(err) }));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Filter size={15} strokeWidth={1.75} />
          <span>{t("filters.headerTitle")}</span>
        </div>
        <div style={{ display: "flex", gap: 6 }}>
          <button
            type="button"
            className={`rf-btn-secondary${subView === "filters" ? " active" : ""}`}
            onClick={() => setSubView("filters")}
          >
            <Filter size={13} />
            <span>{t("filters.subFilters", { count: filters.length })}</span>
          </button>
          <button
            type="button"
            className={`rf-btn-secondary${subView === "labels" ? " active" : ""}`}
            onClick={() => setSubView("labels")}
          >
            <Tag size={13} />
            <span>{t("filters.subLabels", { count: labels.length })}</span>
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        {subView === "labels" ? (
          <div className="rf-page-grid">
            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{editLabelId ? t("filters.editLabelHeading") : t("filters.newLabelHeading")}</span>
                {editLabelId && (
                  <button
                    type="button"
                    className="rf-btn-secondary"
                    onClick={() => {
                      setEditLabelId(null);
                      setLabelName("");
                    }}
                  >
                    {t("contacts.cancelEdit")}
                  </button>
                )}
              </div>
              <div className="rf-field">
                <label>{t("filters.labelNameInput")}</label>
                <input
                  className="rf-input"
                  value={labelName}
                  onChange={(e) => setLabelName(e.target.value)}
                  placeholder={t("filters.labelNamePlaceholder")}
                />
              </div>
              <div className="rf-field">
                <label>{t("filters.labelColorLabel")}</label>
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  {LABEL_SWATCHES.map((hex) => (
                    <button
                      key={hex}
                      type="button"
                      className={`rf-swatch${labelColor === hex ? " active" : ""}`}
                      style={{ background: hex }}
                      onClick={() => setLabelColor(hex)}
                      aria-label={t("filters.pickColorAria", { hex })}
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
                  <span>{labelName.trim() || t("filters.labelPreview")}</span>
                </span>
              </div>
              <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleSaveLabel()}>
                {editLabelId ? t("filters.updateLabelBtn") : t("filters.createLabelBtn")}
              </button>
            </div>

            <div className="rf-section-box">
              <div className="rf-section-heading">
                <span>{t("filters.allLabelsHeading", { count: labels.length })}</span>
              </div>
              {labels.length === 0 ? (
                <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>{t("filters.noLabels")}</div>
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
                        {t("filters.labelCountDetail", { total: l.total_count, unread: l.unread_count })}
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
                        {t("common.edit")}
                      </button>
                      <button
                        type="button"
                        className="rf-btn-danger"
                        disabled={busy}
                        onClick={() => setDeleteLabelTarget({ id: l.id, name: l.name })}
                      >
                        {t("common.delete")}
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
                <span>{t("filters.manualRunHeading")}</span>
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
                        {acct?.display_name ?? f.account_id} / {localizeFolderName(f.role, f.display_name, lang)}
                      </option>
                    );
                  })}
                </select>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleRunFilters(true)}>
                  <Eye size={13} />
                  <span>{t("filters.dryRunBtn")}</span>
                </button>
                <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => void handleRunFilters(false)}>
                  <Play size={13} />
                  <span>{t("filters.runEnabledBtn")}</span>
                </button>
              </div>
              {runReport && (
                <div style={{ marginTop: 4 }}>
                  <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)", marginBottom: 6 }}>
                    {t("filters.runSummary", {
                      mode: runReport.dry_run ? t("filters.runModeDry") : t("filters.runModeLive"),
                      scanned: runReport.scanned,
                      matched: runReport.matched,
                    })}
                  </div>
                  {runReport.previews.length > 0 && (
                    <div className="rf-table-scroll">
                      <table className="rf-audit-table">
                        <thead>
                          <tr>
                            <th scope="col">{t("filters.colSubject")}</th>
                            <th scope="col">{t("filters.colFrom")}</th>
                            <th scope="col">{t("filters.colMatchedRules")}</th>
                            <th scope="col">{t("filters.colActions")}</th>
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
                    </div>
                  )}
                </div>
              )}
            </div>

            <div className="rf-page-grid">
              {/* Ordered Filter Rules List */}
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>{t("filters.rulesHeading")}</span>
                  <button type="button" className="rf-btn-secondary" onClick={resetRuleEditor}>
                    <Plus size={12} />
                    <span>{t("filters.newRuleBtn")}</span>
                  </button>
                </div>
                {filters.length === 0 ? (
                  <div style={{ fontSize: 12, color: "var(--ink-tertiary)" }}>{t("filters.noRules")}</div>
                ) : (
                  filters.map((r, idx) => (
                    <div key={r.id} className="rf-rule-row">
                      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 6 }}>
                        <label style={{ display: "inline-flex", alignItems: "center", gap: 6, fontWeight: 600 }}>
                          <input type="checkbox" checked={r.enabled} onChange={() => void handleToggleRule(r)} />
                          <span>{r.name}</span>
                        </label>
                        <div style={{ display: "flex", gap: 2 }}>
                          <button type="button" className="rf-icon-btn" onClick={() => void handleMoveRule(idx, -1)} title={t("filters.moveUpTip")} disabled={busy || idx === 0}>
                            <ArrowUp size={12} />
                          </button>
                          <button type="button" className="rf-icon-btn" onClick={() => void handleMoveRule(idx, 1)} title={t("filters.moveDownTip")} disabled={busy || idx === filters.length - 1}>
                            <ArrowDown size={12} />
                          </button>
                          <button type="button" className="rf-btn-secondary" disabled={busy} onClick={() => loadRuleIntoEditor(r)}>
                            {t("common.edit")}
                          </button>
                          <button type="button" className="rf-icon-btn" disabled={busy} onClick={() => setDeleteRuleTarget(r)} title={t("filters.deleteRuleTip")}>
                            <Trash2 size={12} />
                          </button>
                        </div>
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                        {t("filters.condPrefix", {
                          mode: r.match_mode === "all" ? t("filters.matchAllShort") : t("filters.matchAnyShort"),
                        })}
                        {r.conditions.map((c) => `${t(FIELD_LABEL_KEYS[c.field])} ${t(OP_LABEL_KEYS[c.op])} ${c.value}`).join(" ; ")}
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>
                        {t("filters.actionPrefix")}
                        {r.actions.map((a) => describeAction(a, folders, t, lang)).join(" · ")}
                        {r.stop_processing ? t("filters.stopProcessingBadge") : ""}
                      </div>
                    </div>
                  ))
                )}
              </div>

              {/* Filter Rule Editor */}
              <div className="rf-section-box">
                <div className="rf-section-heading">
                  <span>{editingRuleId ? t("filters.editRuleHeading") : t("filters.newRuleHeading")}</span>
                  {editingRuleId && (
                    <button type="button" className="rf-btn-secondary" disabled={busy} onClick={resetRuleEditor}>
                      {t("contacts.cancelEdit")}
                    </button>
                  )}
                </div>
                <div className="rf-field">
                  <label>{t("filters.ruleNameLabel")}</label>
                  <input
                    className="rf-input"
                    value={ruleName}
                    onChange={(e) => setRuleName(e.target.value)}
                    placeholder={t("filters.ruleNamePlaceholder")}
                  />
                </div>
                <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)", gap: 8 }}>
                  <div className="rf-field" style={{ minWidth: 0 }}>
                    <label>{t("filters.matchLogicLabel")}</label>
                    <select className="rf-input" style={{ width: "100%", maxWidth: "100%", minWidth: 0 }} value={matchMode} onChange={(e) => setMatchMode(e.target.value as FilterMatchMode)}>
                      <option value="all">{t("filters.matchAllLong")}</option>
                      <option value="any">{t("filters.matchAnyLong")}</option>
                    </select>
                  </div>
                  <div className="rf-field" style={{ minWidth: 0 }}>
                    <label>{t("filters.scopeAccountLabel")}</label>
                    <select className="rf-input" style={{ width: "100%", maxWidth: "100%", minWidth: 0 }} value={ruleAccountId} onChange={(e) => setRuleAccountId(e.target.value)}>
                      <option value="">{t("attach.allAccounts")}</option>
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
                    <label>{t("filters.conditionsLabel")}</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => setConditions((prev) => [...prev, { field: "from", op: "contains", value: "" }])}
                    >
                      <Plus size={11} />
                      <span>{t("filters.addConditionBtn")}</span>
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
                                          : nextField === "account"
                                            ? "equals"
                                            : c.op === "is_true" ||
                                                c.op === "is_false" ||
                                                c.op === "greater_than" ||
                                                c.op === "less_than"
                                              ? "contains"
                                              : c.op,
                                    value:
                                      nextField === "has_attachment" ||
                                      nextField === "account" ||
                                      nextField === "size_kb" ||
                                      c.field === "account" ||
                                      c.field === "size_kb"
                                        ? ""
                                        : c.value,
                                  }
                                : c,
                            ),
                          );
                        }}
                      >
                        {(Object.keys(FIELD_LABEL_KEYS) as FilterField[]).map((k) => (
                          <option key={k} value={k}>
                            {t(FIELD_LABEL_KEYS[k])}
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
                            <option value="is_true">{t("filters.opIsTrue")}</option>
                            <option value="is_false">{t("filters.opIsFalse")}</option>
                          </>
                        ) : cond.field === "size_kb" ? (
                          <>
                            <option value="greater_than">{t("filters.opGreaterThan")}</option>
                            <option value="less_than">{t("filters.opLessThan")}</option>
                            <option value="equals">{t("filters.opEquals")}</option>
                          </>
                        ) : cond.field === "account" ? (
                          <option value="equals">{t("filters.opEquals")}</option>
                        ) : (
                          <>
                            <option value="contains">{t("filters.opContains")}</option>
                            <option value="not_contains">{t("filters.opNotContains")}</option>
                            <option value="equals">{t("filters.opEquals")}</option>
                            <option value="starts_with">{t("filters.opStartsWith")}</option>
                            <option value="ends_with">{t("filters.opEndsWith")}</option>
                          </>
                        )}
                      </select>
                      {cond.field === "account" ? (
                        <select
                          className="rf-input"
                          value={cond.value}
                          onChange={(e) =>
                            setConditions((prev) =>
                              prev.map((c, i) => (i === idx ? { ...c, value: e.target.value } : c)),
                            )
                          }
                        >
                          <option value="">{t("filters.chooseAccountOption")}</option>
                          {accounts.map((a) => (
                            <option key={a.id} value={a.id}>
                              {a.display_name} ({a.email})
                            </option>
                          ))}
                        </select>
                      ) : (
                        <input
                          className="rf-input"
                          type={cond.field === "size_kb" ? "number" : "text"}
                          min={cond.field === "size_kb" ? 0 : undefined}
                          disabled={cond.field === "has_attachment"}
                          value={cond.value}
                          placeholder={
                            cond.field === "has_attachment"
                              ? t("filters.noValueNeeded")
                              : cond.field === "size_kb"
                                ? t("filters.sizeThresholdPlaceholder")
                                : t("filters.keywordOrEmailPlaceholder")
                          }
                          onChange={(e) =>
                            setConditions((prev) =>
                              prev.map((c, i) => (i === idx ? { ...c, value: e.target.value } : c)),
                            )
                          }
                        />
                      )}
                      <button
                        type="button"
                        className="rf-icon-btn"
                        disabled={conditions.length <= 1}
                        aria-label={t("filters.removeConditionAria")}
                        title={t("filters.removeConditionAria")}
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
                    <label>{t("filters.actionsLabel")}</label>
                    <button
                      type="button"
                      className="rf-btn-secondary"
                      onClick={() => setActions((prev) => [...prev, { type: "mark_read" }])}
                    >
                      <Plus size={11} />
                      <span>{t("filters.addActionBtn")}</span>
                    </button>
                  </div>
                  {actions.map((act, idx) => (
                    <div key={idx} style={{ display: "grid", gridTemplateColumns: "140px 1fr 26px", gap: 4, marginTop: 4 }}>
                      <select
                        className="rf-input"
                        value={act.type}
                        onChange={(e) => {
                          const actType = e.target.value as FilterAction["type"];
                          let nextAct: FilterAction;
                          if (actType === "add_label") nextAct = { type: "add_label", label_name: labels[0]?.name ?? t("filters.defaultImportantLabel") };
                          else if (actType === "move_to_folder") nextAct = { type: "move_to_folder", folder_id: folders[0]?.id ?? "" };
                          else nextAct = { type: actType } as FilterAction;
                          setActions((prev) => prev.map((a, i) => (i === idx ? nextAct : a)));
                        }}
                      >
                        <option value="mark_read">{t("ctx.markRead")}</option>
                        <option value="mark_unread">{t("ctx.markUnread")}</option>
                        <option value="star">{t("ctx.star")}</option>
                        <option value="add_label">{t("filters.actAddLabelOpt")}</option>
                        <option value="move_to_folder">{t("filters.actMoveFolderOpt")}</option>
                        <option value="archive">{t("ctx.archive")}</option>
                        <option value="move_to_trash">{t("ctx.moveToTrash")}</option>
                        <option value="move_to_junk">{t("filters.actMoveToJunk")}</option>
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
                          placeholder={t("filters.labelInputPlaceholder")}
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
                              {localizeFolderName(f.role, f.display_name, lang)} ({f.imap_name})
                            </option>
                          ))}
                        </select>
                      ) : (
                        <div style={{ display: "flex", alignItems: "center", fontSize: 11.5, color: "var(--ink-tertiary)", paddingLeft: 6 }}>
                          {t("filters.noExtraParams")}
                        </div>
                      )}

                      <button
                        type="button"
                        className="rf-icon-btn"
                        disabled={actions.length <= 1}
                        aria-label={t("filters.removeActionAria")}
                        title={t("filters.removeActionAria")}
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
                  <span>{t("filters.stopProcessingCheck")}</span>
                  <input type="checkbox" checked={stopProcessing} onChange={(e) => setStopProcessing(e.target.checked)} />
                </label>

                <button type="button" className="rf-btn-primary" disabled={busy} onClick={() => void handleSaveRule()}>
                  {editingRuleId ? t("filters.updateRuleBtn") : t("filters.saveRuleBtn")}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={Boolean(deleteLabelTarget)}
        title={t("filters.deleteLabelTitle")}
        description={t("filters.deleteLabelDesc", { name: deleteLabelTarget?.name ?? "" })}
        cancelLabel={t("common.cancel")}
        confirmLabel={busy ? t("common.deleting") : t("modal.confirmDelete")}
        confirmDanger
        busy={busy}
        onCancel={() => !busy && setDeleteLabelTarget(null)}
        onConfirm={() => {
          if (!deleteLabelTarget) return;
          const target = deleteLabelTarget;
          setDeleteLabelTarget(null);
          void handleDeleteLabel(target.id, target.name);
        }}
      />

      <ConfirmDialog
        open={Boolean(deleteRuleTarget)}
        title={t("filters.deleteRuleTitle")}
        description={t("filters.deleteRuleDesc", { name: deleteRuleTarget?.name ?? "" })}
        cancelLabel={t("common.cancel")}
        confirmLabel={busy ? t("common.deleting") : t("modal.confirmDelete")}
        confirmDanger
        busy={busy}
        onCancel={() => !busy && setDeleteRuleTarget(null)}
        onConfirm={() => {
          if (!deleteRuleTarget) return;
          const targetId = deleteRuleTarget.id;
          setDeleteRuleTarget(null);
          void handleDeleteRule(targetId);
        }}
      />
    </div>
  );
}
