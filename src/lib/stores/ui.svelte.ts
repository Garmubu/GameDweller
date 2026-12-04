/** Cross-page interface requests. */
export const ui = $state({
  /** Incremented to ask the Discover page to focus its search field. */
  searchFocusRequest: 0,
});

export function requestSearchFocus(): void {
  ui.searchFocusRequest += 1;
}
