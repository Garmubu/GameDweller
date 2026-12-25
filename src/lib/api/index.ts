import { call } from './core';
import type {
  ActivityEvent,
  ActivityFilter,
  AppInfo,
  AppSettings,
  BackupsOverview,
  CatalogForm,
  ClientDescription,
  ClientForm,
  BuiltinAction,
  BuiltinOverview,
  ClientInfo,
  ClientKind,
  ClientSettings,
  DefinitionInfo,
  DefinitionListing,
  Download,
  DlcInfo,
  ExeSelection,
  FeaturedResponse,
  Game,
  GameCrossSeed,
  GameDetails,
  GameDlcs,
  GameRequirements,
  GameUpdates,
  GameSource,
  IgdbStatus,
  Indexer,
  IndexerForm,
  IndexerStatus,
  IndexerTestResult,
  Installation,
  InstallationView,
  InstallOptions,
  InstallPreview,
  InstallStatus,
  LibraryQuery,
  NetworkMode,
  Prerequisite,
  PrerequisiteProgress,
  Release,
  ReleaseSearchResponse,
  RemovalOutcome,
  RemovalPreview,
  SandboxieView,
  ScanReport,
  SearchResponse,
  SecurityReport,
  TestStatus,
  TorrentFile,
  Tracker,
  UninstallOutcome,
  UninstallPreview,
  UpdateCheck,
  UpdatesOverview,
  UpdateStatus,
} from './types';

export { toApiError } from './core';
export type * from './types';
export { ACTIVE_DOWNLOAD_STATES, GAME_STATUSES } from './types';

export const activityApi = {
  list: (filter: ActivityFilter) => call<ActivityEvent[]>('activity_list', { filter }),
};

export const appApi = {
  info: () => call<AppInfo>('app_info'),
  openLogFolder: () => call<void>('open_log_folder'),
};

export const settingsApi = {
  get: () => call<AppSettings>('get_settings'),
  update: (settings: AppSettings) => call<AppSettings>('update_settings', { settings }),
  /** Fails with a `folder.*` error when the games folder is refused. */
  checkFolder: (path: string) => call<void>('folders_check', { path }),
};

export const discoverApi = {
  search: (query: string) => call<SearchResponse>('discover_search', { query }),
  /** Games of the publishers and studios whose name answers `query`. */
  company: (query: string) => call<SearchResponse>('discover_company', { query }),
  featured: () => call<FeaturedResponse>('discover_featured'),
  details: (source: GameSource, id: number) => call<GameDetails>('game_details', { source, id }),
  dlcs: (appid: number) => call<DlcInfo[]>('game_dlcs', { appid }),
};

export const libraryApi = {
  add: (source: GameSource, id: number) => call<Game>('library_add', { source, id }),
  list: (query: LibraryQuery) => call<Game[]>('library_list', { query }),
  get: (id: number) => call<Game>('library_get', { id }),
  genres: () => call<string[]>('library_genres'),
  removePreview: (id: number) => call<RemovalPreview>('library_remove_preview', { id }),
  /** Removes the game and deletes it from the computer; `confirmedPath` repeats an
   * installation folder outside the games folder. */
  remove: (id: number, confirmedPath: string | null) =>
    call<RemovalOutcome>('library_remove', { id, confirmedPath }),
  refreshMetadata: (id: number) => call<Game>('library_refresh_metadata', { id }),
  scanStart: () => call<boolean>('library_scan_start'),
  scanReport: () => call<ScanReport>('library_scan_report'),
  associateFolder: (path: string, source: GameSource, id: number) =>
    call<Game>('library_associate_folder', { path, source, id }),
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
  status: () => call<Record<string, IndexerStatus>>('indexers_status'),
  resume: (id: number) => call<void>('indexers_resume', { id }),
  addCatalog: (form: CatalogForm) => call<Indexer>('indexers_add_catalog', { form }),
  updateCatalog: (id: number, form: CatalogForm) => call<Indexer>('indexers_update_catalog', { id, form }),
  testCatalogForm: (id: number | null, form: CatalogForm) =>
    call<IndexerTestResult>('indexers_test_catalog_form', { id, form }),
  openCustomDir: () => call<void>('indexers_open_custom_dir'),
  testForm: (id: number | null, url: string, apiKey: string | null) =>
    call<IndexerTestResult>('indexers_test_form', { id, url, apiKey }),
};

export const definitionsApi = {
  list: () => call<DefinitionListing>('indexer_definitions_list'),
  refresh: () => call<DefinitionListing>('indexer_definitions_refresh'),
  get: (id: string) => call<DefinitionInfo>('indexer_definition_get', { id }),
};

export const searchApi = {
  /** Searches the game, or one of its DLC. */
  search: (gameId: number, dlcAppid: number | null = null) =>
    call<ReleaseSearchResponse>('search_releases', { gameId, dlcAppid }),
  previous: (gameId: number) => call<Release[]>('releases_for_game', { gameId }),
};

export const clientApi = {
  kinds: () => call<ClientDescription[]>('client_kinds'),
  /** Saved settings of a kind of client, or of the chosen one. */
  get: (kind: ClientKind | null = null) => call<ClientSettings>('client_get', { kind }),
  test: (form: ClientForm) => call<ClientInfo>('client_test', { form }),
  save: (form: ClientForm) => call<ClientSettings>('client_save', { form }),
};

export const crossSeedApi = {
  ofGame: (gameId: number) => call<GameCrossSeed>('cross_seed_of_game', { gameId }),
  search: (gameId: number) => call<number>('cross_seed_search', { gameId }),
  remove: (infoHash: string) => call<void>('cross_seed_remove', { infoHash }),
  removeAll: () => call<number>('cross_seed_remove_all'),
  count: () => call<number>('cross_seed_count'),
};

export const downloadsApi = {
  start: (releaseId: number) => call<Download>('download_release', { releaseId }),
  list: () => call<Download[]>('downloads_list'),
  forGame: (gameId: number) => call<Download[]>('downloads_for_game', { gameId }),
  remove: (id: number, removeFromClient: boolean, deleteFiles: boolean) =>
    call<void>('download_remove', { id, removeFromClient, deleteFiles }),
  /** Checks the password of a protected download; returns the report of the extracted files. */
  unlock: (id: number, password: string) => call<number>('downloads_unlock', { id, password }),
  passwordNote: (id: number) => call<string | null>('downloads_password_note', { id }),
  files: (id: number) => call<TorrentFile[]>('download_files', { id }),
  trackers: (id: number) => call<Tracker[]>('download_trackers', { id }),
  /** The integrated client and its torrents. */
  builtin: () => call<BuiltinOverview>('builtin_overview'),
  builtinAction: (infoHash: string, action: BuiltinAction) =>
    call<void>('builtin_action', { infoHash, action }),
  deleteSharedFiles: (id: number) => call<void>('download_delete_shared_files', { id }),
  /** Closes the integrated client before an update. */
  builtinShutdown: () => call<void>('builtin_shutdown'),
};

export const securityApi = {
  runStatic: (downloadId: number) => call<number>('analysis_static_run', { downloadId }),
  forGame: (gameId: number) => call<SecurityReport[]>('security_reports_for_game', { gameId }),
  get: (id: number) => call<SecurityReport>('security_report_get', { id }),
};

export const installApi = {
  /** `overGame` and `destination`: see `InstallOptions`. */
  preview: (downloadId: number, overGame: boolean | null, destination: string | null) =>
    call<InstallPreview>('install_preview', { downloadId, overGame, destination }),
  start: (downloadId: number, options: InstallOptions) =>
    call<void>('install_start', { downloadId, options }),
  cancel: (gameId: number) => call<boolean>('install_cancel', { gameId }),
  status: () => call<InstallStatus[]>('install_status'),
  get: (gameId: number) => call<InstallationView | null>('installation_get', { gameId }),
  executables: (gameId: number) => call<ExeSelection>('installation_executables', { gameId }),
  setExecutable: (gameId: number, executable: string, args: string | null) =>
    call<Installation>('installation_set_executable', { gameId, executable, arguments: args }),
  /** An empty text means that the version is not known. */
  setVersion: (gameId: number, version: string) =>
    call<Installation>('installation_set_version', { gameId, version }),
  openFolder: (gameId: number) => call<void>('installation_open_folder', { gameId }),
  forget: (gameId: number) => call<void>('installation_forget', { gameId }),
  uninstallPreview: (gameId: number) => call<UninstallPreview>('installation_uninstall_preview', { gameId }),
  /** `confirmedPath` repeats the folder when it is outside the games folder. */
  uninstall: (gameId: number, confirmedPath: string | null) =>
    call<UninstallOutcome>('installation_uninstall', { gameId, confirmedPath }),
  /** Goes back to the version installed before the last update. */
  rollBack: (gameId: number) => call<void>('installation_roll_back', { gameId }),
  backups: () => call<BackupsOverview>('backups_overview'),
  /** Returns the bytes freed. */
  deleteBackups: () => call<number>('backups_delete'),
  launch: (gameId: number) => call<void>('game_launch', { gameId }),
  running: () => call<number[]>('games_running'),
};

export const dlcApi = {
  forGame: (gameId: number) => call<GameDlcs>('dlcs_for_game', { gameId }),
  setInstalled: (gameId: number, dlc: DlcInfo, installed: boolean) =>
    call<void>('dlc_set_installed', { gameId, appid: dlc.appid, title: dlc.title, installed }),
};

export const updatesApi = {
  /** Null when the game is not installed. */
  forGame: (gameId: number) => call<GameUpdates | null>('updates_for_game', { gameId }),
  check: (gameId: number) => call<UpdateCheck>('updates_check', { gameId }),
  /** Returns how many games were added to the queue. */
  checkAll: () => call<number>('updates_check_all'),
  status: () => call<UpdateStatus>('updates_status'),
  setIgnored: (gameId: number, version: string | null, build: string | null, ignored: boolean) =>
    call<void>('updates_set_ignored', { gameId, version, build, ignored }),
  setWatched: (gameId: number, watched: boolean) => call<void>('updates_set_watched', { gameId, watched }),
  overview: () => call<UpdatesOverview>('updates_overview'),
};

export const sandboxApi = {
  status: () => call<SandboxieView>('sandboxie_status'),
  install: () => call<SandboxieView>('sandboxie_install'),
};

export const prerequisitesApi = {
  forGame: (gameId: number) => call<GameRequirements>('prerequisites_for_game', { gameId }),
  progress: () => call<PrerequisiteProgress | null>('prerequisites_progress'),
  /** Installs a component from the site of Microsoft. */
  install: (prerequisite: Prerequisite) => call<'done' | 'restart_needed'>('prerequisite_install', { prerequisite }),
};

export const testsApi = {
  start: (downloadId: number, executable: string | null = null, network: NetworkMode = 'strict') =>
    call<number>('test_start', { downloadId, executable, network }),
  cancel: (reportId: number) => call<boolean>('test_cancel', { reportId }),
  finishNow: (reportId: number) => call<boolean>('test_finish_now', { reportId }),
  status: () => call<TestStatus[]>('tests_status'),
};
