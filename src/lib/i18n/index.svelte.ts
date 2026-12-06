import type { Locale } from '$lib/utils/format';

import { type Dictionary, interpolate, lookup, type Params } from './core';
import de from './de.json';
import en from './en.json';
import es from './es.json';
import fr from './fr.json';
import italian from './it.json';

export type { Locale };

const dictionaries: Record<Locale, Dictionary> = { fr, en, es, it: italian, de };

/** The five languages, each named in its own language (like `UI_LANGUAGES` in cinearr). */
export const LANGUAGES: { id: Locale; name: string }[] = [
  { id: 'en', name: 'English' },
  { id: 'fr', name: 'Français' },
  { id: 'es', name: 'Español' },
  { id: 'it', name: 'Italiano' },
  { id: 'de', name: 'Deutsch' },
];

const state = $state({ locale: 'en' as Locale });

export function setLocale(locale: Locale): void {
  state.locale = locale in dictionaries ? locale : 'en';
  if (typeof document !== 'undefined') {
    document.documentElement.lang = locale;
  }
}

export function getLocale(): Locale {
  return state.locale;
}

/** Translates `key`. Falls back to English, then to the key itself. Reactive. */
export function t(key: string, params?: Params): string {
  const template = lookup(dictionaries[state.locale], key) ?? lookup(dictionaries.en, key);
  return template === undefined ? key : interpolate(template, params, state.locale);
}

/** Translates `key` if it exists, otherwise returns `fallback`. */
export function tOr(key: string, fallback: string, params?: Params): string {
  const template = lookup(dictionaries[state.locale], key) ?? lookup(dictionaries.en, key);
  return template === undefined ? fallback : interpolate(template, params, state.locale);
}

/**
 * Translates an error code with its variable part (`{detail}`). Without detail, the
 * placeholder and its punctuation are dropped. Falls back to `fallback` for unknown codes.
 */
export function tError(key: string, fallback: string, detail: string | null | undefined): string {
  let template = lookup(dictionaries[state.locale], key) ?? lookup(dictionaries.en, key);
  if (template === undefined) return fallback;
  if (!detail) {
    template = template
      .replace(/\s*\(\{detail\}\)/g, '')
      .replace(/\s*:\s*\{detail\}/g, '')
      .replace(/\s*\{detail\}/g, '');
  }
  return interpolate(template, { detail: detail ?? '' }, state.locale);
}
