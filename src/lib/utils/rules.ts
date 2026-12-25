import type { RuleDescription } from '$lib/api';

/** Description of a sandbox rule in the language of the interface (as in `rules.toml`:
 * French, or English for every other language). */
export function ruleText(description: RuleDescription | undefined, locale: string): string | null {
  if (!description) return null;
  return locale === 'fr' ? description.fr : description.en;
}
