/** Nested translation dictionary. Leaves are message templates. */
export interface Dictionary {
  [key: string]: string | Dictionary;
}

export type Params = Record<string, string | number>;

/** Returns the template at `key` (dot separated path), or `undefined`. */
export function lookup(dictionary: Dictionary, key: string): string | undefined {
  let node: string | Dictionary | undefined = dictionary;
  for (const part of key.split('.')) {
    if (node === undefined || typeof node === 'string') {
      return undefined;
    }
    node = node[part];
  }
  return typeof node === 'string' ? node : undefined;
}

/**
 * Replaces `{name}` placeholders. A `{count, plural, one {…} other {…}}` block picks a
 * form from the numeric parameter (`#` inside a form is replaced by the number).
 */
export function interpolate(template: string, params: Params = {}, locale = 'fr'): string {
  const withPlurals = template.replace(
    /\{(\w+), plural, ((?:[=\w]+ \{[^}]*\}\s*)+)\}/g,
    (_match, name: string, forms: string) => {
      const value = Number(params[name] ?? 0);
      const options = new Map<string, string>();
      for (const form of forms.matchAll(/([=\w]+) \{([^}]*)\}/g)) {
        options.set(form[1] ?? '', form[2] ?? '');
      }
      const category = new Intl.PluralRules(locale).select(value);
      const chosen = options.get(`=${value}`) ?? options.get(category) ?? options.get('other') ?? '';
      return chosen.replace(/#/g, String(value));
    },
  );
  return withPlurals.replace(/\{(\w+)\}/g, (match, name: string) =>
    name in params ? String(params[name]) : match,
  );
}

/** Lists every leaf key of a dictionary (used to check that translations are complete). */
export function leafKeys(dictionary: Dictionary, prefix = ''): string[] {
  const keys: string[] = [];
  for (const [key, value] of Object.entries(dictionary)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof value === 'string') {
      keys.push(path);
    } else {
      keys.push(...leafKeys(value, path));
    }
  }
  return keys.sort();
}
