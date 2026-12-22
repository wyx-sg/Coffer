// Lightweight English / 简体中文 i18n provider (no external runtime dependency).
// Components use `tr("English text", { vars })` or the `useTranslation()` hook;
// Chinese entries live in `src/locales/zh/*` keyed by the English source text.
import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { enCore, zhLocales } from "./locales";

export type Language = "en" | "zh";
export type TranslationVars = Record<string, string | number> | string;
export type TranslateFn = (key: string, options?: TranslationVars) => string;

const STORAGE_KEY = "coffer.language";

export function interpolate(template: string, vars?: TranslationVars): string {
  if (!vars || typeof vars === "string") return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = vars[name];
    return value === undefined || value === null ? match : String(value);
  });
}

function readLanguage(): Language {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (stored === "zh" || stored === "en") return stored;
    return navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en";
  } catch {
    return "en";
  }
}

let activeLanguage: Language = readLanguage();

function applyDocumentLanguage(language: Language): void {
  try {
    document.documentElement.lang = language === "zh" ? "zh-CN" : "en";
  } catch {
    // ignore outside DOM
  }
}

applyDocumentLanguage(activeLanguage);

function translateWith(language: Language, key: string, options?: TranslationVars): string {
  const table = language === "zh" ? zhLocales : enCore;
  const fallback = language === "zh" ? enCore[key] : undefined;
  const found = table[key] ?? fallback;
  if (found !== undefined) return interpolate(found, options);
  if (typeof options === "string") return options;
  return interpolate(key, options);
}

/** Translate using the active language (safe for helpers and event handlers). */
export function tr(key: string, options?: TranslationVars): string {
  return translateWith(activeLanguage, key, options);
}

export function getLanguage(): Language {
  return activeLanguage;
}

export function setLanguage(language: Language): void {
  activeLanguage = language;
  applyDocumentLanguage(language);
  try {
    localStorage.setItem(STORAGE_KEY, language);
  } catch {
    // ignore storage failure
  }
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent("coffer-language-change", { detail: language }));
  }
}

interface I18nValue {
  language: Language;
  t: TranslateFn;
}

const I18nContext = createContext<I18nValue>({
  language: "en",
  t: (key, options) => translateWith("en", key, options),
});

export function I18nProvider({ children }: { children: ReactNode }) {
  const [language, setLanguageState] = useState<Language>(() => getLanguage());
  useEffect(() => {
    activeLanguage = language;
    applyDocumentLanguage(language);
  }, [language]);
  useEffect(() => {
    const onChange = (event: Event) => {
      const detail = (event as CustomEvent<Language>).detail;
      const next = detail ?? readLanguage();
      activeLanguage = next;
      setLanguageState(next);
    };
    const onStorage = (event: StorageEvent) => {
      if (event.key === STORAGE_KEY) {
        const next = readLanguage();
        activeLanguage = next;
        setLanguageState(next);
      }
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
      t: (key: string, options?: TranslationVars) => translateWith(language, key, options),
    }),
    [language],
  );
  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useTranslation(): I18nValue {
  return useContext(I18nContext);
}
