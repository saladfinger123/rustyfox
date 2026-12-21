import { useEffect, useRef } from "react";
import { Command } from "cmdk";
import { useI18n } from "../i18n";
import type {
  AccentMode,
  DensityMode,
  LanguagePreference,
  PaneLayout,
  SettingsSection,
  ShortcutScheme,
  ThemePreference,
} from "../types";
import { getSchemeLabel } from "../utils/mail";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  languagePref?: LanguagePreference;
  themePref: ThemePreference;
  density: DensityMode;
  accent: AccentMode;
  layout: PaneLayout;
  shortcutScheme: ShortcutScheme;
  canViewRawSource?: boolean;
  onCompose: () => void;
  onSync: () => void;
  onViewRawSource?: () => void;
  onCycleLanguage?: () => void;
  onCycleTheme: () => void;
  onToggleDensity: () => void;
  onToggleAccent: () => void;
  onToggleLayout: () => void;
  onCycleShortcuts: () => void;
  onOpenMcpTab: () => void;
  onOpenAccountsTab: () => void;
  onOpenArchiveTab: () => void;
  onOpenFiltersTab: () => void;
  onOpenContactsTab: () => void;
  onOpenAttachmentsTab: () => void;
  onOpenSettings: (section?: SettingsSection) => void;
  onRebuildIndex: () => void;
  onCheckUpdate?: () => void;
}

export function CommandPalette({
  open,
  onClose,
  languagePref = "system",
  themePref,
  density,
  accent,
  layout,
  shortcutScheme,
  canViewRawSource = false,
  onCompose,
  onSync,
  onViewRawSource,
  onCycleLanguage,
  onCycleTheme,
  onToggleDensity,
  onToggleAccent,
  onToggleLayout,
  onCycleShortcuts,
  onOpenMcpTab,
  onOpenAccountsTab,
  onOpenArchiveTab,
  onOpenFiltersTab,
  onOpenContactsTab,
  onOpenAttachmentsTab,
  onOpenSettings,
  onRebuildIndex,
  onCheckUpdate,
}: CommandPaletteProps) {
  const { lang, t } = useI18n();
  const previousFocusRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    previousFocusRef.current = document.activeElement as HTMLElement | null;
    return () => {
      previousFocusRef.current?.focus();
    };
  }, [open]);

  if (!open) return null;

  const run = (fn: () => void) => {
    fn();
    onClose();
  };

  const themeLabel =
    themePref === "system"
      ? t("theme.system")
      : themePref === "light"
        ? t("theme.light")
        : t("theme.dark");
  const langLabel =
    languagePref === "system"
      ? t("lang.system")
      : languagePref === "zh-CN"
        ? t("lang.zhCN")
        : t("lang.enUS");

  return (
    <div className="rf-cmdk-backdrop" onClick={onClose}>
      <div
        className="rf-cmdk-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={t("cmdk.dialogAria")}
        onClick={(e) => e.stopPropagation()}
      >
        <Command label={t("cmdk.label")}>
          <Command.Input autoFocus placeholder={t("cmdk.placeholder")} />
          <Command.List>
            <Command.Empty>{t("cmdk.empty")}</Command.Empty>

            <Command.Group heading={t("cmdk.groupMailTabs")}>
              <Command.Item onSelect={() => run(onCompose)}>
                <span>{t("cmdk.newCompose")}</span>
                <span className="rf-search-kbd">{shortcutScheme === "gmail" ? "C" : "Ctrl+N"}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onSync)}>
                <span>{t("cmdk.syncNow")}</span>
                <span className="rf-search-kbd">{shortcutScheme === "outlook" ? "F9" : "F5"}</span>
              </Command.Item>
              {canViewRawSource && onViewRawSource && (
                <Command.Item onSelect={() => run(onViewRawSource)}>
                  <span>{t("cmdk.viewRawSource")}</span>
                  <span className="rf-search-kbd">Ctrl+Alt+U</span>
                </Command.Item>
              )}
              <Command.Item onSelect={() => run(onOpenAttachmentsTab)}>
                <span>{t("cmdk.openAttachments")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenContactsTab)}>
                <span>{t("cmdk.openContacts")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenFiltersTab)}>
                <span>{t("cmdk.openFilters")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings())}>
                <span>{t("cmdk.openSettings")}</span>
                <span className="rf-search-kbd">Ctrl+,</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading={t("cmdk.groupSettings")}>
              <Command.Item onSelect={() => run(() => onOpenSettings("general"))}>
                <span>{t("cmdk.secGeneral")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("reading_compose"))}>
                <span>{t("cmdk.secReadingCompose")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("signatures"))}>
                <span>{t("cmdk.secSignatures")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("privacy"))}>
                <span>{t("cmdk.secPrivacy")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("shortcuts"))}>
                <span>{t("cmdk.secShortcuts")}</span>
                <span className="rf-search-kbd">?</span>
              </Command.Item>
              <Command.Item onSelect={() => run(() => onOpenSettings("storage_about"))}>
                <span>{t("cmdk.secStorageAbout")}</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading={t("cmdk.groupAppearance")}>
              {onCycleLanguage && (
                <Command.Item onSelect={() => run(onCycleLanguage)}>
                  <span>{t("cmdk.cycleLanguage", { lang: langLabel })}</span>
                </Command.Item>
              )}
              <Command.Item onSelect={() => run(onCycleTheme)}>
                <span>{t("cmdk.cycleTheme", { theme: themeLabel })}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleDensity)}>
                <span>
                  {t("cmdk.toggleDensity", {
                    density: density === "compact" ? t("density.compact") : t("density.comfortable"),
                  })}
                </span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleAccent)}>
                <span>
                  {t("cmdk.toggleAccent", {
                    accent: accent === "blue" ? t("accent.blue") : t("accent.copper"),
                  })}
                </span>
              </Command.Item>
              <Command.Item onSelect={() => run(onToggleLayout)}>
                <span>
                  {t("cmdk.toggleLayout", {
                    layout: layout === "right" ? t("layout.right") : t("layout.bottom"),
                  })}
                </span>
                <span className="rf-search-kbd">Ctrl+Shift+L</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onCycleShortcuts)}>
                <span>{t("cmdk.cycleShortcuts", { scheme: getSchemeLabel(shortcutScheme, lang) })}</span>
              </Command.Item>
            </Command.Group>

            <Command.Group heading={t("cmdk.groupMcpArchive")}>
              <Command.Item onSelect={() => run(onOpenMcpTab)}>
                <span>{t("cmdk.openMcp")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenAccountsTab)}>
                <span>{t("cmdk.openAccounts")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onOpenArchiveTab)}>
                <span>{t("cmdk.openArchive")}</span>
              </Command.Item>
              <Command.Item onSelect={() => run(onRebuildIndex)}>
                <span>{t("cmdk.rebuildIndex")}</span>
              </Command.Item>
              {onCheckUpdate && (
                <Command.Item onSelect={() => run(onCheckUpdate)}>
                  <span>{t("cmdk.checkUpdate")}</span>
                </Command.Item>
              )}
            </Command.Group>
          </Command.List>
        </Command>
      </div>
    </div>
  );
}
