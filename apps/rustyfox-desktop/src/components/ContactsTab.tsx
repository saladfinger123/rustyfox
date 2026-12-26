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
import { useI18n } from "../i18n";
import type { Contact } from "../types";
import { ConfirmDialog } from "./ConfirmDialog";
import { isValidRecipientEntry } from "./RecipientInput";

interface ContactsTabProps {
  onComposeTo: (to: string) => void;
  initialSearch?: string;
}

export function ContactsTab({ onComposeTo, initialSearch = "" }: ContactsTabProps) {
  const { t, lang } = useI18n();
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [loading, setLoading] = useState(false);
  const [search, setSearch] = useState(initialSearch);
  const [activeGroup, setActiveGroup] = useState<string>("__all__");

  useEffect(() => {
    if (initialSearch) {
      setSearch(initialSearch);
      setActiveGroup("__all__");
    }
  }, [initialSearch]);

  const [editingId, setEditingId] = useState<string | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const showForm = formOpen || Boolean(editingId);
  const [displayName, setDisplayName] = useState("");
  const [email, setEmail] = useState("");
  const [groupName, setGroupName] = useState("");
  const [notes, setNotes] = useState("");
  const [saving, setSaving] = useState(false);
  const [importing, setImporting] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Contact | null>(null);
  const [deleting, setDeleting] = useState(false);

  const loadContacts = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.listContacts();
      setContacts(list);
    } catch (err) {
      toast.error(t("contacts.loadFailed", { err: String(err) }));
    } finally {
      setLoading(false);
    }
  }, [t]);

  useEffect(() => {
    void loadContacts();
  }, [loadContacts]);

  const groups = useMemo(() => {
    const counts = new Map<string, number>();
    for (const c of contacts) {
      const g = c.group_name.trim() || "__ungrouped__";
      counts.set(g, (counts.get(g) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort((a, b) => {
      const la = a[0] === "__ungrouped__" ? t("contacts.ungrouped") : a[0];
      const lb = b[0] === "__ungrouped__" ? t("contacts.ungrouped") : b[0];
      return la.localeCompare(lb, lang);
    });
  }, [contacts, lang, t]);

  const filteredContacts = useMemo(() => {
    const q = search.trim().toLowerCase();
    return contacts.filter((c) => {
      const grp = c.group_name.trim() || "__ungrouped__";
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
    setFormOpen(false);
    setDisplayName("");
    setEmail("");
    setGroupName("");
    setNotes("");
  };

  const handleSave = async () => {
    const cleanEmail = email.trim().toLowerCase();
    if (!cleanEmail || !isValidRecipientEntry(cleanEmail)) {
      toast.error(t("contacts.invalidEmail"));
      return;
    }
    const collision = contacts.find(
      (c) => c.email.trim().toLowerCase() === cleanEmail && c.id !== editingId,
    );
    if (collision) {
      toast.error(t("contacts.duplicateEmail", { email: cleanEmail, name: collision.display_name }));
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
      toast.success(editingId ? t("contacts.updated") : t("contacts.added"));
      resetForm();
      await loadContacts();
    } catch (err) {
      toast.error(t("contacts.saveFailed", { err: String(err) }));
    } finally {
      setSaving(false);
    }
  };

  const handleImportVcf = async () => {
    let path: string | null = null;
    if (isTauriRuntime()) {
      try {
        path = await api.pickPath("vcf-file");
      } catch (err) {
        toast.error(t("contacts.importFailed", { err: String(err) }));
        return;
      }
      if (!path) return;
    } else {
      path = "Contacts.vcf";
    }
    setImporting(true);
    try {
      const res = await api.importContactsVcf(path);
      toast.success(t("contacts.imported", { imported: res.imported, updated: res.updated }));
      await loadContacts();
    } catch (err) {
      toast.error(t("contacts.importFailed", { err: String(err) }));
    } finally {
      setImporting(false);
    }
  };

  const handleExportVcf = async () => {
    if (exporting) return;
    let path: string | null = null;
    if (isTauriRuntime()) {
      try {
        path = await api.pickPath("save-vcf");
      } catch (err) {
        toast.error(t("contacts.exportFailed", { err: String(err) }));
        return;
      }
      if (!path) return;
    } else {
      path = "rustyfox-contacts.vcf";
    }
    setExporting(true);
    try {
      const count = await api.exportContactsVcf(path);
      toast.success(t("contacts.exported", { count, path }));
    } catch (err) {
      toast.error(t("contacts.exportFailed", { err: String(err) }));
    } finally {
      setExporting(false);
    }
  };

  return (
    <div className="rf-page-tab">
      <div className="rf-page-header">
        <div className="rf-page-title">
          <Users size={15} strokeWidth={1.75} />
          <span>{t("contacts.title")}</span>
        </div>
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <button
            type="button"
            className="rf-btn-primary"
            onClick={() => {
              setEditingId(null);
              setDisplayName("");
              setEmail("");
              setGroupName("");
              setNotes("");
              setFormOpen(true);
            }}
          >
            <Plus size={13} />
            <span>{t("contacts.addHeading")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={importing}
            onClick={() => void handleImportVcf()}
          >
            <Upload size={13} />
            <span>{importing ? t("contacts.importing") : t("contacts.importBtn")}</span>
          </button>
          <button
            type="button"
            className="rf-btn-secondary"
            disabled={contacts.length === 0 || exporting}
            onClick={() => void handleExportVcf()}
          >
            <Download size={13} />
            <span>{t("contacts.exportBtn")}</span>
          </button>
        </div>
      </div>

      <div className="rf-page-scroll">
        <p className="rf-page-subtitle">{t("contacts.subtitle")}</p>
        <div className="rf-page-stack">
          {/* Collapsible on-demand Add/Edit Form */}
          {showForm && (
            <form
              className="rf-section-box"
              onSubmit={(e) => {
                e.preventDefault();
                void handleSave();
              }}
            >
              <div className="rf-section-heading">
                <span>{editingId ? t("contacts.editHeading") : t("contacts.addHeading")}</span>
                <button type="button" className="rf-btn-secondary" onClick={resetForm}>
                  {editingId ? t("contacts.cancelEdit") : t("common.cancel")}
                </button>
              </div>
              <div className="rf-field-grid">
                <div className="rf-field">
                  <label>{t("contacts.nameLabel")}</label>
                  <input
                    className="rf-input"
                    value={displayName}
                    onChange={(e) => setDisplayName(e.target.value)}
                    placeholder={t("contacts.namePlaceholder")}
                  />
                </div>
                <div className="rf-field">
                  <label>{t("contacts.emailLabel")}</label>
                  <input
                    className="rf-input mono"
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    placeholder="name@example.com"
                  />
                </div>
                <div className="rf-field">
                  <label>{t("contacts.groupLabel")}</label>
                  <input
                    className="rf-input"
                    value={groupName}
                    onChange={(e) => setGroupName(e.target.value)}
                    placeholder={t("contacts.groupPlaceholder")}
                  />
                </div>
              </div>
              <div className="rf-field">
                <label>{t("contacts.notesLabel")}</label>
                <textarea
                  className="rf-input"
                  rows={2}
                  value={notes}
                  onChange={(e) => setNotes(e.target.value)}
                  placeholder={t("contacts.notesPlaceholder")}
                  style={{ resize: "vertical", minHeight: 52 }}
                />
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button
                  type="submit"
                  className="rf-btn-primary"
                  disabled={saving}
                >
                  <Plus size={13} />
                  <span>
                    {saving
                      ? t("common.saving")
                      : editingId
                        ? t("contacts.saveChangesBtn")
                        : t("contacts.addBtn")}
                  </span>
                </button>
              </div>
            </form>
          )}

          {/* Primary: Group Filter + List */}
          <div className="rf-section-box">
            <div className="rf-section-heading">
              <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                <Users size={13} />
                <span>
                  {t("contacts.listHeading", { shown: filteredContacts.length, total: contacts.length })}
                </span>
              </span>
            </div>
            <div className="rf-search-bar" style={{ width: "100%" }}>
              <Search size={13} />
              <input
                className="rf-search-input"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t("contacts.searchPlaceholder")}
              />
            </div>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              <button
                type="button"
                className={`rf-chip${activeGroup === "__all__" ? " active" : ""}`}
                onClick={() => setActiveGroup("__all__")}
              >
                {t("contacts.allGroupCount", { count: contacts.length })}
              </button>
              {groups.map(([grp, count]) => (
                <button
                  key={grp}
                  type="button"
                  className={`rf-chip${activeGroup === grp ? " active" : ""}`}
                  onClick={() => setActiveGroup(grp)}
                >
                  {grp === "__ungrouped__" ? t("contacts.ungrouped") : grp} ({count})
                </button>
              ))}
            </div>

            {loading ? (
              <div style={{ fontSize: 12, color: "var(--ink-tertiary)", padding: "16px 0" }}>
                {t("contacts.loading")}
              </div>
            ) : filteredContacts.length === 0 ? (
              <div style={{ fontSize: 12.5, color: "var(--ink-tertiary)", padding: "16px 0" }}>
                {t("contacts.empty")}
              </div>
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                {filteredContacts.map((c) => (
                  <div key={c.id} className="rf-rule-row">
                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0, flexWrap: "wrap" }}>
                        <strong style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {c.display_name}
                        </strong>
                        {c.group_name && <span className="rf-badge-tag">{c.group_name}</span>}
                        {c.frequency > 0 && (
                          <span className="mono tabular" style={{ fontSize: 10.5, color: "var(--ink-tertiary)" }}>
                            {t("contacts.frequency", { count: c.frequency })}
                          </span>
                        )}
                      </div>
                      <div style={{ display: "inline-flex", gap: 4, flexShrink: 0 }}>
                        <button
                          type="button"
                          className="rf-btn-secondary"
                          title={t("contacts.composeTip")}
                          onClick={() =>
                            onComposeTo(
                              c.display_name && c.display_name !== c.email
                                ? `${c.display_name} <${c.email}>`
                                : c.email,
                            )
                          }
                        >
                          <Mail size={12} />
                          <span>{t("contacts.composeBtn")}</span>
                        </button>
                        <button
                          type="button"
                          className="rf-icon-btn"
                          title={t("common.edit")}
                          onClick={() => {
                            setFormOpen(true);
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
                          title={t("common.delete")}
                          onClick={() => setDeleteTarget(c)}
                        >
                          <Trash2 size={12} />
                        </button>
                      </div>
                    </div>
                    <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)", wordBreak: "break-all" }}>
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
        title={t("contacts.deleteTitle")}
        description={
          deleteTarget
            ? t("contacts.deleteDesc", {
                name: deleteTarget.display_name,
                email: deleteTarget.email,
              })
            : ""
        }
        cancelLabel={t("common.cancel")}
        confirmLabel={deleting ? t("common.deleting") : t("modal.confirmDelete")}
        confirmDanger
        busy={deleting}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={() => {
          if (!deleteTarget) return;
          const targetId = deleteTarget.id;
          setDeleteTarget(null);
          setDeleting(true);
          void api
            .deleteContact(targetId)
            .then(async () => {
              if (editingId === targetId) resetForm();
              const remaining = await api.listContacts();
              setContacts(remaining);
              if (activeGroup !== "__all__") {
                const stillHasGroup = remaining.some(
                  (c) => (c.group_name.trim() || "__ungrouped__") === activeGroup,
                );
                if (!stillHasGroup) setActiveGroup("__all__");
              }
              toast.success(t("contacts.deleted"));
            })
            .catch((err) => toast.error(t("contacts.deleteFailed", { err: String(err) })))
            .finally(() => setDeleting(false));
        }}
      />
    </div>
  );
}
