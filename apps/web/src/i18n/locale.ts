import { catalogs, messageKeys, type Catalog, type MessageKey } from "./catalog.ts";

export const LOCALES = ["en", "pt"] as const;

export type Locale = (typeof LOCALES)[number];

export const LOCALE_STORAGE_KEY = "jarvis.locale";

export type { MessageKey };

export function isLocale(value: string | null | undefined): value is Locale {
  return value === "en" || value === "pt";
}

/** Query `lang` wins. An explicit invalid value falls back to English. An empty query uses storage, then English. */
export function resolveLocale(search: string, stored: string | null | undefined): Locale {
  const params = new URLSearchParams(search.replace(/^\?/, ""));
  if (!params.has("lang")) {
    return isLocale(stored) ? stored : "en";
  }
  const query = params.get("lang");
  return isLocale(query) ? query : "en";
}

export function lookup(
  locale: Locale,
  key: MessageKey,
  tables: Record<Locale, Catalog> = catalogs,
): string {
  const value = tables[locale][key];
  if (value.length > 0) return value;
  return tables.en[key];
}

export function translate(locale: Locale, key: MessageKey): string {
  return lookup(locale, key);
}

/** English keeps the given href. Portuguese sets `lang=pt` and keeps the rest. */
export function applyLocale(href: string, locale: Locale): string {
  if (locale === "en") return href;
  const hashAt = href.indexOf("#");
  const hash = hashAt >= 0 ? href.slice(hashAt) : "";
  const before = hashAt >= 0 ? href.slice(0, hashAt) : href;
  const queryAt = before.indexOf("?");
  const path = queryAt >= 0 ? before.slice(0, queryAt) : before;
  const params = new URLSearchParams(queryAt >= 0 ? before.slice(queryAt + 1) : "");
  params.set("lang", "pt");
  return `${path}?${params.toString()}${hash}`;
}

export function localeSwitchHref(pathname: string, search: string, locale: Locale): string {
  const params = new URLSearchParams(search.replace(/^\?/, ""));
  params.set("lang", locale);
  const path = pathname === "" ? "/" : pathname;
  return `${path}?${params.toString()}`;
}

export function catalogKeysMatch(): boolean {
  const expected = [...messageKeys].sort().join("\n");
  const enKeys = Object.keys(catalogs.en).sort().join("\n");
  const ptKeys = Object.keys(catalogs.pt).sort().join("\n");
  return enKeys === expected && ptKeys === expected;
}

export function readStoredLocale(storage: Pick<Storage, "getItem"> | null): string | null {
  if (!storage) return null;
  try {
    return storage.getItem(LOCALE_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function writeStoredLocale(storage: Pick<Storage, "setItem"> | null, locale: Locale): void {
  if (!storage) return;
  try {
    storage.setItem(LOCALE_STORAGE_KEY, locale);
  } catch {
    // The query string still selects the locale when storage is blocked.
  }
}
