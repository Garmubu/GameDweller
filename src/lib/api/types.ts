// Types mirrored from the Rust backend (serde, camelCase).

export type Theme = 'dark' | 'light' | 'system';
export type Language = 'fr' | 'en';

export interface AppSettings {
  libraryDir: string | null;
  language: Language;
  theme: Theme;
  checkUpdatesOnStartup: boolean;
  allowInstallWithoutTest: boolean;
  sandboxInstallTimeoutSecs: number;
  sandboxRunSecs: number;
  sandboxIdleSecs: number;
  prowlarrUrl: string | null;
}

export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
  logDir: string;
  defaultLibraryDir: string;
}

export interface ActivityEvent {
  id: number;
  timestamp: number;
  kind: string;
  level: 'info' | 'success' | 'warning' | 'error';
  gameId: number | null;
  gameTitle: string | null;
  message: string;
  data: Record<string, unknown> | null;
}

// ----- Games and metadata -----

export type GameSource = 'steam' | 'igdb';

export type GameStatus =
  | 'wanted'
  | 'searching'
  | 'downloading'
  | 'to_analyze'
  | 'tested'
  | 'installed'
  | 'error';

export const GAME_STATUSES: GameStatus[] = [
  'wanted',
  'searching',
  'downloading',
  'to_analyze',
  'tested',
  'installed',
  'error',
];

export interface Screenshot {
  thumbnail: string;
  full: string;
}

export interface GameImages {
  cover: string | null;
  coverFallback: string | null;
  hero: string | null;
  logo: string | null;
  header: string | null;
  screenshots: Screenshot[];
}

export interface GameSummary {
  source: GameSource;
  sourceId: number;
  title: string;
  cover: string | null;
  coverFallback: string | null;
  releaseDate: string | null;
  discountPercent: number | null;
  libraryId: number | null;
}

export interface GameDetails {
  source: GameSource;
  sourceId: number;
  steamAppid: number | null;
  igdbId: number | null;
  title: string;
  description: string | null;
  releaseDate: string | null;
  releaseDateLabel: string | null;
  comingSoon: boolean;
  genres: string[];
  developers: string[];
  publishers: string[];
  images: GameImages;
  dlcAppids: number[];
  libraryId: number | null;
}

export interface FeaturedSection {
  id: 'new_releases' | 'top_sellers' | 'specials' | 'coming_soon';
  items: GameSummary[];
}

export interface FeaturedResponse {
  sections: FeaturedSection[];
  stale: boolean;
}

export type SourceState =
  | { state: 'ok' }
  | { state: 'disabled' }
  | { state: 'error'; message: string };

export interface SearchResponse {
  items: GameSummary[];
  steam: SourceState;
  igdb: SourceState;
  stale: boolean;
}

export interface DlcInfo {
  appid: number;
  title: string;
  releaseDateLabel: string | null;
  header: string | null;
}

export interface Game {
  id: number;
  steamAppid: number | null;
  igdbId: number | null;
  title: string;
  slug: string;
  description: string | null;
  releaseDate: string | null;
  releaseDateLabel: string | null;
  genres: string[];
  images: GameImages;
  status: GameStatus;
  statusDetail: string | null;
  addedAt: number;
  updatedAt: number;
}

export type LibrarySort = 'title' | 'added_at' | 'release_date' | 'status';

export interface LibraryQuery {
  sort: LibrarySort;
  descending: boolean;
  status: GameStatus | null;
  genre: string | null;
  search: string | null;
}

export interface IgdbStatus {
  configured: boolean;
}
