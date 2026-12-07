import type { CardLayout } from '$lib/api';

/** Width/height ratio of a game card: Steam header (460 × 215) or library cover (2 × 3). */
export function cardAspect(layout: CardLayout): string {
  return layout === 'landscape' ? 'aspect-[460/215]' : 'aspect-[2/3]';
}

/** Columns of a grid of game cards: landscape cards are wider. */
export function cardGrid(layout: CardLayout): string {
  return layout === 'landscape'
    ? 'grid-cols-[repeat(auto-fill,minmax(260px,1fr))]'
    : 'grid-cols-[repeat(auto-fill,minmax(150px,1fr))]';
}
