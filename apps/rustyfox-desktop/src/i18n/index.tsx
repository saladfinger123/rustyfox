import { createContext, useContext, useMemo, type ReactNode } from "react";
import type { FolderRole, ProviderPreset } from "../types";
import { enUS } from "./en-US";
import { zhCN, type I18nKey } from "./zh-CN";

export type LanguagePreference = "system" | "zh-CN" | "en-US";
export type ResolvedLanguage = "zh-CN" | "en-US";
export type { I18nKey };

export type TranslateFn = (key: I18nKey, vars?: Record<string, string | number>) => string;

export function resolveLanguage(pref: LanguagePreference, navigatorLang?: string): ResolvedLanguage {
  if (pref === "zh-CN" || pref === "en-US") return pref;
  const raw =
    navigatorLang ??
    (typeof navigator !== "undefined" ? navigator.language || navigator.languages?.[0] : "zh-CN") ??
    "zh-CN";
  return raw.toLowerCase().startsWith("zh") ? "zh-CN" : "en-US";
}

export function translate(
  lang: ResolvedLanguage,
  key: I18nKey,
  vars?: Record<string, string | number>,
): string {
  const dict = lang === "en-US" ? enUS : zhCN;
  let msg = dict[key] ?? zhCN[key] ?? key;
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      msg = msg.replaceAll(`{${k}}`, String(v));
    }
  }
  return msg;
}

const STANDARD_FOLDER_KEYS: Partial<Record<FolderRole, I18nKey>> = {
  inbox: "folder.inbox",
  sent: "folder.sent",
  drafts: "folder.drafts",
  archive: "folder.archive",
  trash: "folder.trash",
  junk: "folder.junk",
};

const KNOWN_SYSTEM_FOLDER_NAMES = new Set<string>(
  [
    zhCN["folder.inbox"],
    zhCN["folder.sent"],
    zhCN["folder.drafts"],
    zhCN["folder.archive"],
    zhCN["folder.trash"],
    zhCN["folder.junk"],
    enUS["folder.inbox"],
    enUS["folder.sent"],
    enUS["folder.drafts"],
    enUS["folder.archive"],
    enUS["folder.trash"],
    enUS["folder.junk"],
    "sent items",
    "sent messages",
    "deleted items",
    "deleted",
    "spam",
    "draft",
  ].map((s) => s.toLowerCase()),
);

export function localizeFolderName(role: FolderRole, displayName: string, lang: ResolvedLanguage): string {
  const key = STANDARD_FOLDER_KEYS[role];
  if (!key) return displayName;
  if (KNOWN_SYSTEM_FOLDER_NAMES.has(displayName.trim().toLowerCase())) {
    return translate(lang, key);
  }
  return displayName;
}

const PRESET_HOST_KEYS: Record<string, { labelKey: I18nKey; hintKey: I18nKey }> = {
  "imap.qq.com": { labelKey: "preset.qq.label", hintKey: "preset.qq.hint" },
  "imap.163.com": { labelKey: "preset.163.label", hintKey: "preset.163.hint" },
  "imap.126.com": { labelKey: "preset.126.label", hintKey: "preset.126.hint" },
  "imap.vip.163.com": { labelKey: "preset.vip163.label", hintKey: "preset.vip163.hint" },
  "imap.yeah.net": { labelKey: "preset.yeah.label", hintKey: "preset.yeah.hint" },
  "imap.139.com": { labelKey: "preset.139.label", hintKey: "preset.139.hint" },
  "imap.189.cn": { labelKey: "preset.189.label", hintKey: "preset.189.hint" },
  "imap.aliyun.com": { labelKey: "preset.aliyun.label", hintKey: "preset.aliyun.hint" },
  "imap.sina.com": { labelKey: "preset.sina.label", hintKey: "preset.sina.hint" },
  "imap.gmail.com": { labelKey: "preset.gmail.label", hintKey: "preset.gmail.hint" },
  "imap.mail.me.com": { labelKey: "preset.icloud.label", hintKey: "preset.icloud.hint" },
  "outlook.office365.com": { labelKey: "preset.outlook.label", hintKey: "preset.outlook.hint" },
  "imap.mail.yahoo.com": { labelKey: "preset.yahoo.label", hintKey: "preset.yahoo.hint" },
  "imap.fastmail.com": { labelKey: "preset.fastmail.label", hintKey: "preset.fastmail.hint" },
  "imap.zoho.com": { labelKey: "preset.zoho.label", hintKey: "preset.zoho.hint" },
  "imap.zoho.com.cn": { labelKey: "preset.zohoCn.label", hintKey: "preset.zohoCn.hint" },
  "imap.sohu.com": { labelKey: "preset.sohu.label", hintKey: "preset.sohu.hint" },
};

export function localizePreset(
  preset: ProviderPreset,
  lang: ResolvedLanguage,
): { label: string; auth_hint: string } {
  const keys = PRESET_HOST_KEYS[preset.imap_host.toLowerCase()];
  if (!keys) {
    return { label: preset.label, auth_hint: preset.auth_hint };
  }
  return {
    label: translate(lang, keys.labelKey),
    auth_hint: translate(lang, keys.hintKey),
  };
}

interface I18nContextValue {
  lang: ResolvedLanguage;
  isZh: boolean;
  t: TranslateFn;
}

const I18nContext = createContext<I18nContextValue>({
  lang: "zh-CN",
  isZh: true,
  t: (key, vars) => translate("zh-CN", key, vars),
});

export function I18nProvider({
  locale,
  children,
}: {
  locale: ResolvedLanguage;
  children: ReactNode;
}) {
  const value = useMemo<I18nContextValue>(
    () => ({
      lang: locale,
      isZh: locale === "zh-CN",
      t: (key, vars) => translate(locale, key, vars),
    }),
    [locale],
  );
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}
