import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import GameCard from './GameCard.svelte';

const props = {
  title: 'Portal 2',
  cover: 'https://cdn/620/library_600x900.jpg',
  coverFallback: null,
  landscape: 'https://cdn/620/header.jpg',
  onopen: () => {},
};

describe('GameCard', () => {
  it('shows the header image in landscape', () => {
    const { body } = render(GameCard, { props: { ...props, layout: 'landscape' } });
    expect(body).toContain('aspect-[460/215]');
    expect(body).toContain('src="https://cdn/620/header.jpg"');
  });

  it('shows the cover in portrait', () => {
    const { body } = render(GameCard, { props: { ...props, layout: 'portrait' } });
    expect(body).toContain('aspect-[2/3]');
    expect(body).toContain('src="https://cdn/620/library_600x900.jpg"');
  });

  it('falls back to the cover when there is no wide image', () => {
    const { body } = render(GameCard, { props: { ...props, landscape: null, layout: 'landscape' } });
    expect(body).toContain('aspect-[460/215]');
    expect(body).toContain('src="https://cdn/620/library_600x900.jpg"');
  });
});
