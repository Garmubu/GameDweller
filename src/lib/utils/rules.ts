import type { RuleDescription } from '$lib/api';

/** Description of a sandbox rule in the language of the interface (French or English, as
 * written in `rules.toml`). */
export function ruleText(description: RuleDescription | undefined, locale: string): string | null {
  if (!description) return null;
  return locale === 'en' ? description.en : description.fr;
}
