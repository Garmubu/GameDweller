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
  LibraryQuery,
  SearchResponse,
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
