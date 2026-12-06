import { type Dictionary, interpolate, lookup, type Params } from './core';
import en from './en.json';
import fr from './fr.json';

export type Locale = 'fr' | 'en';

const dictionaries: Record<Locale, Dictionary> = { fr, en };

const state = $state({ locale: 'fr' as Locale });

export function setLocale(locale: Locale): void {
  state.locale = locale;
  if (typeof document !== 'undefined') {
    document.documentElement.lang = locale;
  }
}

export function getLocale(): Locale {
  return state.locale;
}

/** Translates `key`. Falls back to French, then to the key itself. Reactive. */
export function t(key: string, params?: Params): string {
  const template = lookup(dictionaries[state.locale], key) ?? lookup(dictionaries.fr, key);
  return template === undefined ? key : interpolate(template, params, state.locale);
}

/** Translates `key` if it exists, otherwise returns `fallback`. */
export function tOr(key: string, fallback: string, params?: Params): string {
  const template = lookup(dictionaries[state.locale], key) ?? lookup(dictionaries.fr, key);
  return template === undefined ? fallback : interpolate(template, params, state.locale);
}

/**
 * Translates an error code with its variable part (`{detail}`). Without detail, the
 * placeholder and its punctuation are dropped. Falls back to `fallback` for unknown codes.
 */
export function tError(key: string, fallback: string, detail: string | null | undefined): string {
  let template = lookup(dictionaries[state.locale], key) ?? lookup(dictionaries.fr, key);
  if (template === undefined) return fallback;
  if (!detail) {
    template = template
      .replace(/\s*\(\{detail\}\)/g, '')
      .replace(/\s*:\s*\{detail\}/g, '')
      .replace(/\s*\{detail\}/g, '');
  }
  return interpolate(template, { detail: detail ?? '' }, state.locale);
}
