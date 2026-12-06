import { createContext, useContext, useEffect, useMemo, type ReactNode } from "react";
import {
  LOCALES,
  localeSwitchHref,
  readStoredLocale,
  resolveLocale,
  translate,
  writeStoredLocale,
  isLocale,
  type Locale,
  type MessageKey,
} from "./locale.ts";

interface I18nValue {
  locale: Locale;
  t: (key: MessageKey) => string;
}

const I18nContext = createContext<I18nValue | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const locale = useMemo(
    () => resolveLocale(window.location.search, readStoredLocale(window.localStorage)),
    [],
  );

  useEffect(() => {
    document.documentElement.lang = locale;
    const query = new URLSearchParams(window.location.search).get("lang");
    if (isLocale(query)) writeStoredLocale(window.localStorage, locale);
  }, [locale]);

  const value = useMemo<I18nValue>(
    () => ({
      locale,
      t: (key) => translate(locale, key),
    }),
    [locale],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nValue {
  const value = useContext(I18nContext);
  if (!value) throw new Error("useI18n requires I18nProvider");
  return value;
}

export function LocaleSwitch() {
  const { locale, t } = useI18n();
  const pathname = window.location.pathname || "/";
  const search = window.location.search;
  return (
    <div className="rail-locale-block">
      <p className="rail-label">{t("shell.language")}</p>
      <div className="rail-locale" data-locale-switch="" data-current={locale}>
        {LOCALES.map((code) => (
          <a
            key={code}
            href={localeSwitchHref(pathname, search, code)}
            hrefLang={code}
            lang={code}
            data-locale={code}
            aria-current={locale === code ? "true" : undefined}
          >
            {t(code === "en" ? "locale.en" : "locale.pt")}
          </a>
        ))}
      </div>
    </div>
  );
}
