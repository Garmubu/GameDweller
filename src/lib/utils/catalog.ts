import type { DefinitionMeta } from '$lib/api';

/** Filters of the catalog of indexer definitions. */
export interface CatalogFilter {
  query: string;
  type: string;
  language: string;
  /** Hide the sites known to list no game. Sites not checked yet stay visible. */
  gamesOnly: boolean;
}

/** Whether a definition passes the filters of the catalog. */
export function matchesDefinition(definition: DefinitionMeta, filter: CatalogFilter): boolean {
  const text = filter.query.trim().toLowerCase();
  if (text && !`${definition.name} ${definition.description} ${definition.id}`.toLowerCase().includes(text)) {
    return false;
  }
  // `null`: categories not read yet (first launch); the site is kept until it is known.
  if (filter.gamesOnly && definition.games === false) return false;
  if (filter.type && definition.type !== filter.type) return false;
  if (filter.language && !(definition.language ?? '').toLowerCase().startsWith(filter.language)) return false;
  return true;
}

/** The suggested definitions present in the catalog, in the order of `ids`. */
export function suggestedDefinitions(definitions: DefinitionMeta[], ids: readonly string[]): DefinitionMeta[] {
  return ids.flatMap((id) => definitions.find((definition) => definition.id === id) ?? []);
}

/** Identifiers of the definitions already configured as indexers. */
export function configuredDefinitions(indexers: { definitionId: string | null }[]): string[] {
  return indexers.flatMap((indexer) => (indexer.definitionId ? [indexer.definitionId] : []));
}

/** Whether the categories of the definitions are being read in the background. */
export function isIndexing(listing: { indexing: boolean } | null): boolean {
  return listing?.indexing === true;
}

/** Colour classes of the type chip (public, semi-private, private). */
export function typeClass(kind: string): string {
  if (kind === 'public') return 'border-success/40 text-success';
  if (kind === 'private') return 'border-danger/40 text-danger';
  return 'border-warning/40 text-warning';
}
