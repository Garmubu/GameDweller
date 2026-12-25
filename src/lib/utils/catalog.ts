import type { DefinitionMeta, Indexer, IndexerTestResult } from '$lib/api';

import { t } from '$lib/i18n/index.svelte';

import { errorMessage, translateError } from './errors';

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

/** Identifiers of the definitions already configured as indexers. */
export function configuredDefinitions(indexers: { definitionId: string | null }[]): string[] {
  return indexers.flatMap((indexer) => (indexer.definitionId ? [indexer.definitionId] : []));
}

/** Address of a site without its scheme, nor its query, which may hold a key. */
export function siteHost(url: string): string {
  return url.replace(/^https?:\/\//i, '').replace(/\?.*$/, '').replace(/\/$/, '');
}

/** Line under the name of an indexer: where it comes from, its address and its priority. */
export function indexerDetail(
  indexer: Pick<Indexer, 'kind' | 'source' | 'definitionId' | 'url' | 'priority' | 'hasApiKey'>,
): string {
  const parts =
    indexer.kind === 'cardigann'
      ? [indexer.definitionId, indexer.source === 'custom' && t('catalog.custom'), siteHost(indexer.url)]
      : [
          indexer.source === 'prowlarr' ? 'Prowlarr' : 'Torznab',
          siteHost(indexer.url),
          !indexer.hasApiKey && t('indexers.noKey'),
        ];
  return [...parts, t('indexers.priority', { n: indexer.priority })].filter(Boolean).join(' · ');
}

/** Whether the categories of the definitions are being read in the background. */
export function isIndexing(listing: { indexing: boolean } | null): boolean {
  return listing?.indexing === true;
}

/** Colour class of the type tag (public, semi-private, private). */
export function typeClass(kind: string): string {
  if (kind === 'public') return 'tag-success';
  if (kind === 'private') return 'tag-danger';
  return 'tag-warning';
}

/** Result of an indexer test that could not run (the command itself failed). */
export function failedTest(error: unknown): IndexerTestResult {
  return { ok: false, message: errorMessage(error), code: null, detail: null, serverTitle: null, results: null };
}

/** Sentence of an indexer test: what the indexer answered, or the translated error. */
export function testSentence(kind: string, result: IndexerTestResult): string {
  if (!result.ok) return translateError(result.code, result.message ?? '', result.detail);
  if (kind === 'cardigann') return t('catalog.testOk', { count: result.results ?? 0 });
  return t('indexers.testOk', { server: result.serverTitle ?? 'Torznab' });
}
