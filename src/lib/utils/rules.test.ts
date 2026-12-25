import { describe, expect, it } from 'vitest';
import { ruleText } from './rules';

describe('ruleText', () => {
  const description = { fr: 'Programme déposé', en: 'Program dropped' };

  it('is in French in French, and in English in the other languages', () => {
    expect(ruleText(description, 'fr')).toBe('Programme déposé');
    for (const locale of ['en', 'es', 'it', 'de']) {
      expect(ruleText(description, locale)).toBe('Program dropped');
    }
  });

  it('is nothing for an unknown rule', () => {
    expect(ruleText(undefined, 'fr')).toBeNull();
  });
});
