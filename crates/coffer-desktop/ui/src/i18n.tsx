// Lightweight English / 简体中文 i18n provider (no external runtime dependency).
import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

export type Language = "en" | "zh";

const STORAGE_KEY = "coffer.language";
const dict: Record<Language, Record<string, string>> = {
  en: {
    "common.close": "Close",
    "common.cancel": "Cancel",
    "common.save": "Save",
    "common.discard": "Discard",
    "common.delete": "Delete",
    "common.retry": "Retry",
    "common.undo": "Undo",
    "common.search": "Search",
    "common.clear": "Clear",
    "common.copy": "Copy",
    "common.copied": "Copied",
    "common.open": "Open",
    "common.edit": "Edit",
    "common.add": "Add",
    "common.remove": "Remove",
    "common.loading": "Loading…",
    "common.reveal": "Reveal",
    "common.copyCli": "Copy CLI command",
    "common.openEditor": "Open in editor",
    "common.revealFinder": "Reveal in Finder",
    "common.noResults": "No matches",
    "nav.skipToContent": "Skip to content",
    "nav.agents": "Agents",
    "nav.tools": "Tools",
    "nav.skills": "Skills",
    "nav.knowledge": "Knowledge",
    "nav.secrets": "Secrets",
    "nav.providers": "Providers",
    "nav.channels": "Channels",
    "nav.settings": "Settings",
  },
  zh: {
    "common.close": "关闭",
    "common.cancel": "取消",
    "common.save": "保存",
    "common.discard": "放弃",
    "common.delete": "删除",
    "common.retry": "重试",
    "common.undo": "撤销",
    "common.search": "搜索",
    "common.clear": "清空",
    "common.copy": "复制",
    "common.copied": "已复制",
    "common.open": "打开",
    "common.edit": "编辑",
    "common.add": "添加",
    "common.remove": "移除",
    "common.loading": "加载中…",
    "common.reveal": "查看明文",
    "common.copyCli": "复制 CLI 命令",
    "common.openEditor": "在编辑器中打开",
    "common.revealFinder": "在 Finder 中显示",
    "common.noResults": "没有匹配项",
    "nav.skipToContent": "跳到正文",
    "nav.agents": "Agents",
    "nav.tools": "Tools",
    "nav.skills": "Skills",
    "nav.knowledge": "Knowledge",
    "nav.secrets": "Secrets",
    "nav.providers": "Providers",
    "nav.channels": "Channels",
    "nav.settings": "Settings",
  },
};

export function getLanguage(): Language {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (stored === "zh" || stored === "en") return stored;
    return navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en";
  } catch {
    return "en";
  }
}

export function setLanguage(language: Language): void {
  try {
    localStorage.setItem(STORAGE_KEY, language);
  } catch {
    // ignore storage failure
  }
  window.dispatchEvent(new CustomEvent("coffer-language-change", { detail: language }));
}

interface I18nValue {
  language: Language;
  t: (key: string, options?: string | Record<string, unknown>) => string;
}

const I18nContext = createContext<I18nValue>({ language: "en", t: (k, options) => (typeof options === "string" ? options : k) });

export function I18nProvider({ children }: { children: ReactNode }) {
  const [language, setLanguageState] = useState<Language>(() => getLanguage());
  useEffect(() => {
    const onChange = (event: Event) => {
      const detail = (event as CustomEvent<Language>).detail;
      setLanguageState(detail ?? getLanguage());
    };
    const onStorage = (event: StorageEvent) => {
      if (event.key === STORAGE_KEY) setLanguageState(getLanguage());
    };
    window.addEventListener("coffer-language-change", onChange);
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener("coffer-language-change", onChange);
      window.removeEventListener("storage", onStorage);
    };
  }, []);
  const value = useMemo<I18nValue>(
    () => ({
      language,
      t: (key: string, options?: string | Record<string, unknown>) => {
        const found = dict[language][key] ?? dict.en[key];
        if (found) return found;
        if (typeof options === "string") return options;
        return key;
      },
    }),
    [language],
  );
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useTranslation(): I18nValue {
  return useContext(I18nContext);
}
