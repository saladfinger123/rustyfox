import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Download,
  Mail,
  Pencil,
  Plus,
  Search,
  Trash2,
  Upload,
  Users,
} from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import type { Contact } from "../types";
import { ConfirmDialog } from "./ConfirmDialog";

interface ContactsTabProps {
  onComposeTo: (to: string) => void;
}

export function ContactsTab({ onComposeTo }: ContactsTabProps) {
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [loading, setLoading] = useState(false);
  const [search, setSearch] = useState("");
  const [activeGroup, setActiveGroup] = useState<string>("__all__");

  const [editingId, setEditingId] = useState<string | null>(null);
  const [displayName, setDisplayName] = useState("");
  const [email, setEmail] = useState("");
  const [groupName, setGroupName] = useState("");
  const [notes, setNotes] = useState("");
  const [saving, setSaving] = useState(false);
  const [importing, setImporting] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Contact | null>(null);
  const [deleting, setDeleting] = useState(false);

  const loadContacts = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.listContacts();
      setContacts(list);
    } catch (err) {
      toast.error(`加载通讯录失败：${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadContacts();
  }, [loadContacts]);

  const groups = useMemo(() => {
    const counts = new Map<string, number>();
    for (const c of contacts) {
      const g = c.group_name.trim() || "未分组";
      counts.set(g, (counts.get(g) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort((a, b) => a[0].localeCompare(b[0], "zh-CN"));
  }, [contacts]);

  const filteredContacts = useMemo(() => {
    const q = search.trim().toLowerCase();
    return contacts.filter((c) => {
      const grp = c.group_name.trim() || "未分组";
      if (activeGroup !== "__all__" && grp !== activeGroup) return false;
      if (!q) return true;
      return (
        c.display_name.toLowerCase().includes(q) ||
        c.email.toLowerCase().includes(q) ||
        c.group_name.toLowerCase().includes(q) ||
        c.notes.toLowerCase().includes(q)
      );
    });
  }, [contacts, activeGroup, search]);

  const resetForm = () => {
    setEditingId(null);
    setDisplayName("");
    setEmail("");
    setGroupName("");
    setNotes("");
  };

  const handleSave = async () => {
    const cleanEmail = email.trim();
    if (!cleanEmail.includes("@")) {
      toast.error("请填写有效的邮箱地址");
      return;
    }
    setSaving(true);
    try {
      await api.upsertContact({
        id: editingId,
        display_name: displayName.trim() || cleanEmail.split("@")[0],
        email: cleanEmail,
        group_name: groupName.trim(),
        notes: notes.trim(),
      });
      toast.success(editingId ? "已更新联系人" : "已添加联系人");
      resetForm();
      await loadContacts();
    } catch (err) {
      toast.error(`保存联系人失败：${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleImportVcf = async () => {
    let path: string | null = null;
    if (isTauriRuntime()) {
      path = await api.pickPath("vcf-file");
      if (!path) return;
    } else {
      path = "Foxmail_Contacts.vcf";
    }
    setImporting(true);
    try {
      const res = await api.importContactsVcf(path);
      toast.success(`已导入 vCard 联系人：新增 ${res.imported} 位，更新 ${res.updated} 位`);
      await loadContacts();
    } catch (err) {
      toast.error(`导入 vCard 失败：${String(err)}`);
    } finally {
      setImporting(false);
    }
  };

  const handleExportVcf = async () => {
    let path: string | null = null;
    if (isTauriRuntime()) {
      path = await api.pickPath("save-vcf");
      if (!path) return;
    } else {
      path = "rustyfox-contacts.vcf";
    }
    try {
      const count = await api.exportContactsVcf(path);
      toast.success(`已导出 ${count} 位联系人至 ${path}`);
    } catch (err) {
      toast.error(`导出 vCard 失败：${String(err)}`);
    }
  };

  return (
    <div className="rf-page-shell">
      <div className="rf-page-header">
        <div>
          <h2>通讯录与历史联系人</h2>
          <p>
            管理常用联系人与分组，支持导入/导出标准 vCard（.vcf，兼容 Foxmail）；写信输入收件人时会自动联想已保存联系人与历史往来邮箱。
          </p>
        </div>
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={importing}
            onClick={() => void handleImportVcf()}
          >
            <Upload size={13} />
            <span>{importing ? "导入中..." : "导入 .vcf"}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={contacts.length === 0}
            onClick={() => void handleExportVcf()}
          >
            <Download size={13} />
            <span>导出 .vcf</span>
          </button>
        </div>
      </div>

      <div className="rf-page-body">
        <div className="rf-page-grid">
          {/* Left: Add/Edit Form */}
          <div className="rf-section-box">
            <div className="rf-section-heading">
              <span>{editingId ? "编辑联系人" : "新增联系人"}</span>
              {editingId && (
                <button type="button" className="rf-btn-secondary" onClick={resetForm}>
                  取消编辑
                </button>
              )}
            </div>
            <div className="rf-field">
              <label>显示姓名</label>
              <input
                className="rf-input"
                value={displayName}
                onChange={(e) => setDisplayName(e.target.value)}
                placeholder="例如：周明 · 财务部"
              />
            </div>
            <div className="rf-field">
              <label>邮箱地址</label>
              <input
                className="rf-input mono"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="name@example.com"
              />
            </div>
            <div className="rf-field">
              <label>分组（可选）</label>
              <input
                className="rf-input"
                value={groupName}
                onChange={(e) => setGroupName(e.target.value)}
                placeholder="例如：合作伙伴 / 团队 / 客户"
              />
            </div>
            <div className="rf-field">
              <label>备注（可选）</label>
              <textarea
                className="rf-input"
                rows={3}
                value={notes}
                onChange={(e) => setNotes(e.target.value)}
                placeholder="记录角色或沟通备注"
                style={{ resize: "vertical", minHeight: 62 }}
              />
            </div>
            <button
              type="button"
              className="rf-btn-primary"
              disabled={saving}
              onClick={() => void handleSave()}
            >
              <Plus size={13} />
              <span>{saving ? "保存中..." : editingId ? "保存修改" : "添加联系人"}</span>
            </button>
          </div>

          {/* Right: Group Filter + List */}
          <div className="rf-section-box">
            <div className="rf-section-heading">
              <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                <Users size={13} />
                <span>联系人列表（{filteredContacts.length} / {contacts.length}）</span>
              </span>
            </div>
            <div className="rf-search-wrap" style={{ maxWidth: "100%" }}>
              <Search size={13} className="rf-search-icon" />
              <input
                className="rf-search-input"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="搜索姓名、邮箱、分组或备注..."
              />
            </div>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              <button
                type="button"
                className={`rf-chip-btn${activeGroup === "__all__" ? " active" : ""}`}
                onClick={() => setActiveGroup("__all__")}
              >
                全部 ({contacts.length})
              </button>
              {groups.map(([grp, count]) => (
                <button
                  key={grp}
                  type="button"
                  className={`rf-chip-btn${activeGroup === grp ? " active" : ""}`}
                  onClick={() => setActiveGroup(grp)}
                >
                  {grp} ({count})
                </button>
              ))}
            </div>

            {loading ? (
              <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "16px 0" }}>
                正在加载通讯录...
              </div>
            ) : filteredContacts.length === 0 ? (
              <div style={{ fontSize: 12.5, color: "var(--ink-tertiary)", padding: "16px 0" }}>
                暂无匹配联系人。可点击右上角「导入 .vcf」直接导入 Foxmail 联系人。
              </div>
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                {filteredContacts.map((c) => (
                  <div key={c.id} className="rf-rule-row">
                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                        <strong style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {c.display_name}
                        </strong>
                        {c.group_name && <span className="rf-badge-tag">{c.group_name}</span>}
                        {c.frequency > 0 && (
                          <span className="mono tabular" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                            往来 {c.frequency} 次
                          </span>
                        )}
                      </div>
                      <div style={{ display: "inline-flex", gap: 4 }}>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          title="写邮件给此联系人"
                          onClick={() =>
                            onComposeTo(
                              c.display_name && c.display_name !== c.email
                                ? `${c.display_name} <${c.email}>`
                                : c.email,
                            )
                          }
                        >
                          <Mail size={12} />
                          <span>写信</span>
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          title="编辑"
                          onClick={() => {
                            setEditingId(c.id);
                            setDisplayName(c.display_name);
                            setEmail(c.email);
                            setGroupName(c.group_name);
                            setNotes(c.notes);
                          }}
                        >
                          <Pencil size={12} />
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          title="删除"
                          onClick={() => setDeleteTarget(c)}
                        >
                          <Trash2 size={12} />
                        </button>
                      </div>
                    </div>
                    <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                      {c.email}
                    </div>
                    {c.notes && (
                      <div style={{ fontSize: 11.5, color: "var(--ink-tertiary)" }}>{c.notes}</div>
                    )}
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="确认删除联系人？"
        description={
          deleteTarget
            ? `将从通讯录中移除「${deleteTarget.display_name} <${deleteTarget.email}>」。`
            : ""
        }
        cancelLabel="取消"
        confirmLabel={deleting ? "删除中..." : "确认删除"}
        confirmDanger
        busy={deleting}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={() => {
          if (!deleteTarget) return;
          setDeleting(true);
          void api
            .deleteContact(deleteTarget.id)
            .then(async () => {
              if (editingId === deleteTarget.id) resetForm();
              setDeleteTarget(null);
              await loadContacts();
              toast.success("已删除联系人");
            })
            .catch((err) => toast.error(`删除联系人失败：${String(err)}`))
            .finally(() => setDeleting(false));
        }}
      />
    </div>
  );
}
