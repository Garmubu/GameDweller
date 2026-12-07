import { beforeAll, describe, expect, it } from 'vitest';

import type { DefinitionMeta } from '$lib/api';
import { setLocale } from '$lib/i18n/index.svelte';

import {
  type CatalogFilter,
  configuredDefinitions,
  failedTest,
  isIndexing,
  matchesDefinition,
  suggestedDefinitions,
  testSentence,
} from './catalog';

function definition(overrides: Partial<DefinitionMeta>): DefinitionMeta {
  return {
    id: 'site',
    name: 'Site',
    description: '',
    type: 'public',
    language: 'en-US',
    links: [],
    custom: false,
    games: null,
    ...overrides,
  };
}

const all: CatalogFilter = { query: '', type: '', language: '', gamesOnly: false };

describe('catalog filters', () => {
  it('keeps the sites whose categories are not read yet with "games only"', () => {
    const filter = { ...all, gamesOnly: true };
    expect(matchesDefinition(definition({ games: null }), filter)).toBe(true);
    expect(matchesDefinition(definition({ games: true }), filter)).toBe(true);
    expect(matchesDefinition(definition({ games: false }), filter)).toBe(false);
    expect(matchesDefinition(definition({ games: false }), all)).toBe(true);
  });

  it('searches the name, the description and the identifier', () => {
    const site = definition({ id: '1337x', name: '1337x', description: 'General public tracker' });
    expect(matchesDefinition(site, { ...all, query: '1337' })).toBe(true);
    expect(matchesDefinition(site, { ...all, query: 'PUBLIC tracker' })).toBe(true);
    expect(matchesDefinition(site, { ...all, query: 'anime' })).toBe(false);
  });

  it('filters by type and language', () => {
    const site = definition({ type: 'private', language: 'fr-FR' });
    expect(matchesDefinition(site, { ...all, type: 'private', language: 'fr' })).toBe(true);
    expect(matchesDefinition(site, { ...all, type: 'public' })).toBe(false);
    expect(matchesDefinition(site, { ...all, language: 'en' })).toBe(false);
  });
});

describe('catalog helpers', () => {
  it('orders the suggestions as given and skips the missing ones', () => {
    const definitions = [definition({ id: 'b' }), definition({ id: 'a' })];
    expect(suggestedDefinitions(definitions, ['a', 'missing', 'b']).map((d) => d.id)).toEqual(['a', 'b']);
  });

  it('lists the configured definitions', () => {
    expect(configuredDefinitions([{ definitionId: '1337x' }, { definitionId: null }])).toEqual(['1337x']);
  });

  it('tells when categories are being read', () => {
    expect(isIndexing(null)).toBe(false);
    expect(isIndexing({ indexing: true })).toBe(true);
    expect(isIndexing({ indexing: false })).toBe(false);
  });
});

describe('indexer tests', () => {
  beforeAll(() => setLocale('en'));

  it('describes what the indexer answered', () => {
    const ok = { ok: true, message: null, code: null, detail: null, serverTitle: 'Jackett', results: 3 };
    expect(testSentence('torznab', ok)).toBe('Connected (Jackett).');
    expect(testSentence('cardigann', ok)).toBe('Site reachable: 3 results.');
    expect(testSentence('cardigann', { ...ok, results: 0 })).toBe('Site reachable: no result for the test search.');
  });

  it('turns a failed command into a failed test', () => {
    const result = failedTest(new Error('boom'));
    expect(result.ok).toBe(false);
    expect(result.message).toBe('GameDweller internal error. See the logs (Settings → About).');
    expect(testSentence('torznab', result)).toBe(result.message);
  });
});
