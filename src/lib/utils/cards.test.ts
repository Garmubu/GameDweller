import { describe, expect, it } from 'vitest';

import { cardAspect, cardGrid } from './cards';

describe('game cards', () => {
  it('use the ratio of the layout', () => {
    expect(cardAspect('landscape')).toBe('aspect-[460/215]');
    expect(cardAspect('portrait')).toBe('aspect-[2/3]');
  });

  it('use wider columns in landscape', () => {
    expect(cardGrid('landscape')).toContain('minmax(260px,1fr)');
    expect(cardGrid('portrait')).toContain('minmax(150px,1fr)');
  });
});
