import { call } from './core';
import type {
  AppInfo,
  AppSettings,
  DlcInfo,
  FeaturedResponse,
  Game,
  GameDetails,
  GameSource,
  IgdbStatus,
  Indexer,
  IndexerForm,
  IndexerTestResult,
  LibraryQuery,
  ProwlarrStatus,
  Release,
  ReleaseSearchResponse,
  SearchResponse,
  SyncReport,
} from './types';

export { ApiError, call, toApiError } from './core';
export type * from './types';
export { GAME_STATUSES } from './types';

export const appApi = {
  info: () => call<AppInfo>('app_info'),
  openLogFolder: () => call<void>('open_log_folder'),
};

export const settingsApi = {
  get: () => call<AppSettings>('get_settings'),
  update: (settings: AppSettings) => call<AppSettings>('update_settings', { settings }),
};

export const discoverApi = {
  search: (query: string) => call<SearchResponse>('discover_search', { query }),
  featured: () => call<FeaturedResponse>('discover_featured'),
  details: (source: GameSource, id: number) => call<GameDetails>('game_details', { source, id }),
  dlcs: (appid: number) => call<DlcInfo[]>('game_dlcs', { appid }),
};

export const libraryApi = {
  add: (source: GameSource, id: number) => call<Game>('library_add', { source, id }),
  list: (query: LibraryQuery) => call<Game[]>('library_list', { query }),
  get: (id: number) => call<Game>('library_get', { id }),
  genres: () => call<string[]>('library_genres'),
  remove: (id: number) => call<void>('library_remove', { id }),
  refreshMetadata: (id: number) => call<Game>('library_refresh_metadata', { id }),
};

export const servicesApi = {
  igdbStatus: () => call<IgdbStatus>('igdb_status'),
  igdbTest: (clientId: string, clientSecret: string) =>
    call<void>('igdb_test', { clientId, clientSecret }),
  igdbSave: (clientId: string, clientSecret: string) =>
    call<IgdbStatus>('igdb_save', { clientId, clientSecret }),
  igdbClear: () => call<IgdbStatus>('igdb_clear'),
};

export const indexersApi = {
  list: () => call<Indexer[]>('indexers_list'),
  add: (form: IndexerForm) => call<Indexer>('indexers_add', { form }),
  update: (id: number, form: IndexerForm) => call<Indexer>('indexers_update', { id, form }),
  setEnabled: (id: number, enabled: boolean) => call<Indexer>('indexers_set_enabled', { id, enabled }),
  remove: (id: number) => call<void>('indexers_delete', { id }),
  test: (id: number) => call<IndexerTestResult>('indexers_test', { id }),
  testForm: (id: number | null, url: string, apiKey: string | null) =>
    call<IndexerTestResult>('indexers_test_form', { id, url, apiKey }),
};

export const prowlarrApi = {
  status: () => call<ProwlarrStatus>('prowlarr_status'),
  test: (url: string, apiKey: string | null) => call<string>('prowlarr_test', { url, apiKey }),
  sync: (url: string, apiKey: string | null) => call<SyncReport>('prowlarr_sync', { url, apiKey }),
};

export const searchApi = {
  search: (gameId: number) => call<ReleaseSearchResponse>('search_releases', { gameId }),
  previous: (gameId: number) => call<Release[]>('releases_for_game', { gameId }),
};
