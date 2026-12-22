import enDict from "./locales/en.json";
import arDict from "./locales/ar.json";
import type { LangCode } from "./types";

export interface LocaleInfo {
  code: LangCode;
  name: string;
  sub: string;
  dir: "ltr" | "rtl";
}

export const LOCALES: LocaleInfo[] = [
  { code: "en", name: "English", sub: "English", dir: "ltr" },
  { code: "ar", name: "العربية", sub: "Arabic", dir: "rtl" }
];

export type TranslateFn = (key: string, params?: Record<string, string | number>) => string;

const DICTS: Record<LangCode, Record<string, string>> = {
  en: enDict,
  ar: arDict
};

const STORAGE_KEY = "depurate.lang";

export function detectInitialLang(): LangCode {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === "en" || saved === "ar") return saved;
  } catch {
    // Storage may be restricted in hardened WebViews.
  }
  const nav = (navigator.language || "en").toLowerCase();
  return nav.startsWith("ar") ? "ar" : "en";
}

export function applyLangToDocument(lang: LangCode): void {
  const meta = LOCALES.find((item) => item.code === lang) ?? LOCALES[0];
  document.documentElement.lang = meta.code;
  document.documentElement.dir = meta.dir;
  try {
    localStorage.setItem(STORAGE_KEY, lang);
  } catch {
    // Ignore storage quota or privacy-mode failures.
  }
}

export function translate(
  lang: LangCode,
  key: string,
  params?: Record<string, string | number>
): string {
  const dict = DICTS[lang] ?? DICTS.en;
  let text = dict[key] ?? DICTS.en[key] ?? key;
  if (params) {
    for (const [k, v] of Object.entries(params)) {
      text = text.replaceAll(`{${k}}`, String(v));
    }
  }
  return text;
}
