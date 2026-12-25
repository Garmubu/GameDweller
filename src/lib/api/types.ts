// Types mirrored from the Rust backend (serde, camelCase).

export type Theme = 'dark' | 'light' | 'system';
export type Language = 'fr' | 'en' | 'es' | 'it' | 'de';

export interface AppSettings {
  libraryDir: string | null;
  language: Language;
  theme: Theme;
  checkUpdatesOnStartup: boolean;
  allowInstallWithoutTest: boolean;
  sandboxInstallTimeoutSecs: number;
  sandboxRunSecs: number;
  sandboxIdleSecs: number;
  /** Space left free by an installation, in MB (0: only check that the files fit). */
  minFreeSpaceMb: number;
  afterInstall: AfterInstall;
  pathMappings: PathMapping[];
  /** The first-launch assistant was completed. */
  setupCompleted: boolean;
  gameCardLayout: CardLayout;
  /** Search results that are password-protected archives are hidden. */
  hideProtectedReleases: boolean;
  crossSeed: CrossSeedSettings;
  /** Search the updates of the installed games. */
  checkGameUpdates: boolean;
  /** List the games with sexual content in Discover. */
  showSexualContent: boolean;
}

/** Sharing the downloads on other trackers. */
export interface CrossSeedSettings {
  enabled: boolean;
  /** Ticked indexers. */
  indexers: number[];
  /** Also search the downloads made before. */
  backfill: boolean;
}

export interface CrossSeed {
  infoHash: string;
  indexerName: string;
  name: string;
  state: 'seeding' | 'stopped' | 'checking' | 'missing';
  ratio: number | null;
}

/** What the page of a game shows about cross-seed. */
export interface GameCrossSeed {
  /** The option is on and the game has a completed download. */
  available: boolean;
  /** Error code saying why none of its downloads can be shared. */
  problem: string | null;
  seeds: CrossSeed[];
}

/** Shape of the game cards in the Library and Discover. */
export type CardLayout = 'landscape' | 'portrait';

export type AfterInstall = 'keep' | 'remove_torrent' | 'remove_torrent_and_files';

/** Path seen by a torrent client on another machine, and the same folder here. */
export interface PathMapping {
  remote: string;
  local: string;
}

/** A folder of the games folder that the analysis did not recognise. */
export interface UnknownFolder {
  name: string;
  path: string;
}

/** Running or last analysis of the games folder. */
export interface ScanReport {
  running: boolean;
  startedAt: number | null;
  finishedAt: number | null;
  folder: string | null;
  added: string[];
  linked: number;
  missing: string[];
  unknown: UnknownFolder[];
  errors: ScanError[];
}

/** An error of the analysis (translated from its code). */
export interface ScanError {
  folder: string | null;
  code: string;
  message: string;
  detail: string | null;
}

export interface AppInfo {
  name: string;
  version: string;
  dataDir: string;
  logDir: string;
  defaultLibraryDir: string;
}

export type ActivityKind =
  | 'app_started'
  | 'game_added'
  | 'game_removed'
  | 'search'
  | 'release_sent'
  | 'download_completed'
  | 'download_failed'
  | 'static_analysis'
  | 'sandbox_test'
  | 'installation'
  | 'uninstallation'
  | 'game_launched'
  | 'game_released'
  | 'update_found'
  | 'library_scan'
  | 'indexer_changed'
  | 'settings_changed'
  | 'cross_seed'
  | 'error';

export interface ActivityFilter {
  kinds?: ActivityKind[];
  gameId?: number | null;
  beforeId?: number | null;
  limit?: number;
}

export interface ActivityEvent {
  id: number;
  timestamp: number;
  kind: ActivityKind;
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
  /** Image of the landscape cards; missing for games without a wide image. */
  landscape?: string | null;
  screenshots: Screenshot[];
}

export interface GameSummary {
  source: GameSource;
  sourceId: number;
  title: string;
  cover: string | null;
  coverFallback: string | null;
  landscape: string | null;
  releaseDate: string | null;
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
  /** Kind given by the Steam Store (`game`, `dlc`, `hardware`…). */
  appType: string | null;
  /** False for hardware, software, soundtracks… */
  isGame: boolean;
}

export interface FeaturedSection {
  id: 'new_releases' | 'top_sellers' | 'coming_soon';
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
  /** Publishers and studios found, for a search by company. */
  companies: string[];
  steam: SourceState;
  igdb: SourceState;
  stale: boolean;
  /** Games left out because of their sexual content. */
  hidden: number;
}

export interface DlcInfo {
  appid: number;
  title: string;
  /** ISO date. */
  releaseDate: string | null;
  header: string | null;
  /** Soundtrack, artbook…: nothing that the game uses. */
  extra: boolean;
}

/** `included`: held by the installed release, according to its name. */
export type DlcState = 'installed' | 'included' | 'missing';

export interface GameDlc extends DlcInfo {
  state: DlcState;
  /** Marked as installed by the user. */
  marked: boolean;
}

/** DLC of a game of the library. */
export interface GameDlcs {
  dlcs: GameDlc[];
  /** DLC of the store that are not listed. */
  others: number;
  /** An installed release says that it includes DLC, without naming them. */
  announced: boolean;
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
  /** Set for a game added before its release. */
  releaseState: ReleaseState | null;
  /** Set for an installed game. */
  install: InstallFlags | null;
  /** Set when the removal of the game from the computer is incomplete. */
  removal: RemovalLeft | null;
  addedAt: number;
  updatedAt: number;
}

/** What an incomplete removal of a game from the computer left. */
export interface RemovalLeft {
  /** Files that could not be deleted (the first ones). */
  files: string[];
  fileCount: number;
  /** Torrents that the client could not remove and whose files are not known locally. */
  torrents: string[];
}

/** Downloaded files of a game, before they are deleted. */
export interface DownloadedFiles {
  name: string;
  path: string | null;
  size: number;
}

/** What removing a game will delete from the computer. */
export interface RemovalPreview {
  installation: InstalledFolder | null;
  downloads: DownloadedFiles[];
}

export interface RemovalOutcome {
  /** The game left the library; otherwise `left` says what remains. */
  removed: boolean;
  freed: number;
  left: RemovalLeft;
  /** Torrents that stay in the client (unreachable); their files were deleted. */
  torrentsInClient: string[];
}

export interface InstallFlags {
  /** The folder was not found by the last analysis of the games folder. */
  missing: boolean;
  /** Several executables are possible: the user has to choose. */
  needsExecutable: boolean;
  /** Found by the analysis of the games folder: never tested. */
  foundByScan: boolean;
  /** A newer version was found, that the user did not leave aside. */
  updateAvailable: boolean;
}

/** `upcoming`: not released yet; `released`: released since it was added. */
export type ReleaseState = 'upcoming' | 'released';

export type LibrarySort = 'title' | 'added_at' | 'release_date' | 'status';

export interface LibraryQuery {
  sort: LibrarySort;
  descending: boolean;
  status: GameStatus | null;
  genre: string | null;
  search: string | null;
  /** Only the installed games that have an update. */
  updatesOnly?: boolean;
}

export interface IgdbStatus {
  configured: boolean;
}

// ----- Indexers and releases -----

/** `manual`: Torznab feed; `catalog`/`custom`: site of a definition; `prowlarr`: feed imported by 0.1. */
export type IndexerSource = 'manual' | 'catalog' | 'custom' | 'prowlarr';

export interface Indexer {
  id: number;
  name: string;
  /** `torznab` (feed) or `cardigann` (site of the catalog). */
  kind: 'torznab' | 'cardigann';
  /** Torznab feed, or chosen address of a site (empty: the first of its definition). */
  url: string;
  hasApiKey: boolean;
  categories: number[];
  priority: number;
  enabled: boolean;
  trusted: boolean;
  source: IndexerSource;
  externalId: number | null;
  definitionId: string | null;
  /** Non-secret settings of the definition. */
  settings: Record<string, string>;
  /** Settings kept in the Windows Credential Manager. */
  secretFields: string[];
  /** Private tracker (definition, or ticked for a Torznab feed). */
  private: boolean;
  createdAt: number;
  updatedAt: number;
}

interface IndexerInput {
  name: string;
  url: string;
  categories: number[];
  priority: number;
  enabled: boolean;
  trusted: boolean;
  private: boolean;
}

/** `apiKey`: `null` keeps the stored key, an empty string removes it. */
export interface IndexerForm extends IndexerInput {
  apiKey: string | null;
}

/** Site of the catalog. Every setting goes in `settings`; an empty secret keeps the stored one. */
export interface CatalogForm {
  definitionId: string;
  name: string;
  url: string;
  settings: Record<string, string>;
  categories: number[];
  priority: number;
  enabled: boolean;
  trusted: boolean;
}

export interface IndexerTestResult {
  ok: boolean;
  message: string | null;
  code: string | null;
  detail: string | null;
  serverTitle: string | null;
  /** Results of the test search of a catalog site. */
  results: number | null;
}

/** Indexer paused after failures in a row. */
export interface IndexerStatus {
  failures: number;
  pausedUntil: number | null;
  lastError: string;
}

export type DefinitionType = 'public' | 'semi-private' | 'private' | string;

/** A site of the definition catalog. */
export interface DefinitionMeta {
  id: string;
  name: string;
  description: string;
  type: DefinitionType;
  language: string;
  links: string[];
  custom: boolean;
  /** Whether the site lists games; `null` until its categories are read. */
  games: boolean | null;
}

export interface DefinitionListing {
  definitions: DefinitionMeta[];
  customDir: string;
  fetchedAt: number | null;
  warning: string | null;
  gamesIndexed: number;
  /** Whether the categories are being read in the background. */
  indexing: boolean;
}

/** A setting declared by a definition. */
export interface DefinitionSetting {
  name: string;
  type: string;
  label: string;
  default: string;
  defaults?: string[];
  /** Select options: value, label. */
  options?: [string, string][];
}

export interface DefinitionInfo extends Omit<DefinitionMeta, 'games'> {
  settings: DefinitionSetting[];
  login: string;
  captcha: boolean;
  games: boolean;
}

export type ReleaseType = 'full' | 'repack' | 'update_only' | 'dlc_only';
export type Severity = 'info' | 'medium' | 'high' | 'critical';

export interface RiskFlag {
  code: string;
  severity: Severity;
  params: Record<string, unknown> | null;
}

export interface ParsedRelease {
  title: string;
  version: string | null;
  /** Version an update starts from; absent from the releases found before 0.5.0. */
  fromVersion?: string | null;
  /** Number of an update without version. */
  updateNumber?: number | null;
  build: string | null;
  languages: string[];
  releaseType: ReleaseType;
  group: string | null;
  dlcIncluded: boolean;
  /**
   * DLC of the game the release is named after. `unsure`: nothing says whether the game is
   * there too. Absent from the releases found before 0.5.0.
   */
  dlc?: { appid: number; title: string; content: 'only' | 'with_game' | 'unsure' } | null;
}

export interface Release {
  id: number;
  gameId: number;
  indexerId: number | null;
  indexerName: string | null;
  guid: string;
  title: string;
  size: number | null;
  seeders: number | null;
  leechers: number | null;
  infoHash: string | null;
  hasDownload: boolean;
  publishedAt: number | null;
  version: string | null;
  languages: string[];
  releaseType: ReleaseType | null;
  releaseGroup: string | null;
  parsed: ParsedRelease | null;
  riskFlags: RiskFlag[];
  relevance: number | null;
  /** Password-protected archive: from its name or a note (`probable`), or found encrypted
   * by the static analysis (`confirmed`). */
  protection: Protection | null;
  createdAt: number;
}

export type Protection = 'probable' | 'confirmed';

export interface IndexerOutcome {
  indexerId: number;
  name: string;
  status: 'ok' | 'error' | 'timeout' | 'paused';
  error: string | null;
  errorCode: string | null;
  errorDetail: string | null;
  /** End of the pause of a paused indexer, epoch milliseconds. */
  pausedUntil: number | null;
  count: number;
  durationMs: number;
}

export interface ReleaseSearchResponse {
  query: string;
  releases: Release[];
  indexers: IndexerOutcome[];
}

// ----- Torrent client and downloads -----

export type ClientKind = 'qbittorrent' | 'transmission' | 'deluge' | 'utorrent' | 'builtin';

/** A supported torrent client (its help text is translated: `client.help.<kind>`). */
export interface ClientDescription {
  kind: ClientKind;
  name: string;
  defaultUrl: string;
  /** Whether the client asks for a user name. */
  username: 'required' | 'optional' | 'none';
  /** The client honours a download folder given by GameDweller. */
  savePath: boolean;
  /** The client stops a magnet by itself once its metadata is received. */
  stopsAfterMetadata: boolean;
}

export interface ClientSettings {
  /** A client was saved. */
  configured: boolean;
  kind: ClientKind;
  url: string | null;
  username: string | null;
  hasPassword: boolean;
  category: string;
  savePath: string | null;
  builtin: BuiltinSettings;
  /** Downloads in progress that stay with another client than the chosen one. */
  elsewhere: number;
}

/** Settings of the integrated client. */
export interface BuiltinSettings {
  listenPort: number;
  upnp: boolean;
  /** KiB/s; `null` for no limit. */
  downloadLimit: number | null;
  uploadLimit: number | null;
  /** Sharing stops at this ratio or after this time; `null` for no limit. */
  ratioLimit: number | null;
  seedMinutes: number | null;
  /** `host:port` of a SOCKS5 proxy. */
  proxy: string | null;
}

/** Client settings typed in the form. Without `password`, the stored one is used. */
export interface ClientForm {
  kind: ClientKind;
  url: string;
  username: string | null;
  password: string | null;
  category: string;
  savePath: string | null;
  builtin: BuiltinSettings;
}

export interface ClientInfo {
  name: string;
  version: string;
  apiVersion: string;
  /** Warning codes (`client.warnings.<code>`). */
  warnings: string[];
}

export type DownloadState =
  | 'preparing'
  | 'metadata'
  | 'queued'
  | 'checking'
  | 'downloading'
  | 'stalled'
  | 'paused'
  | 'completed'
  | 'blocked'
  | 'error'
  | 'missing';

export interface Download {
  id: number;
  releaseId: number;
  releaseTitle: string;
  releaseType: ReleaseType | null;
  gameId: number;
  gameTitle: string;
  gameCover: string | null;
  clientId: number | null;
  clientHash: string | null;
  savePath: string | null;
  contentPath: string | null;
  state: DownloadState;
  progress: number;
  downloadSpeed: number;
  etaSeconds: number | null;
  totalSize: number | null;
  excludedFiles: string[];
  fileFindings: RiskFlag[];
  error: string | null;
  /** Password-protected archive (`probable`: password note; `confirmed`: encrypted). */
  protection: Protection | null;
  /** Note giving the password (path in the download). */
  passwordNote: string | null;
  createdAt: number;
  updatedAt: number;
  completedAt: number | null;
  /** Name of the indexer the release comes from. */
  indexer: string | null;
  /** The game of this download is installed. */
  installed: boolean;
  /** Given to the integrated client. */
  integrated: boolean;
  // What the client tells while the download runs, `null` for what it does not tell.
  uploadSpeed: number | null;
  ratio: number | null;
  /** Connected peers that have the whole torrent, and the others. */
  seeds: number | null;
  peers: number | null;
  /** The same ones, as announced by the trackers. */
  swarmSeeds: number | null;
  swarmPeers: number | null;
}

export type BuiltinState =
  | 'waiting'
  | 'paused'
  | 'metadata'
  | 'checking'
  | 'downloading'
  | 'stalled'
  | 'seeding'
  | 'completed'
  | 'error';

/** A torrent of the integrated client, as it is now. */
export interface BuiltinTorrent {
  infoHash: string;
  state: BuiltinState;
  /** Place in the queue of the unfinished downloads, from 1. */
  rank: number | null;
  size: number;
  done: number;
  downloadSpeed: number;
  uploadSpeed: number;
  etaSeconds: number | null;
  uploaded: number;
  ratio: number;
  /** Connected peers that have the whole torrent, and the others; `null` when it does not run. */
  seeds: number | null;
  peers: number | null;
  /** The same ones, as announced by the trackers. */
  swarmSeeds: number | null;
  swarmPeers: number | null;
  /** Last error of a tracker, without its address. */
  trackerError: string | null;
  private: boolean;
  folder: string;
  addedAt: number;
  finishedAt: number | null;
  error: string | null;
}

/** The integrated client, for the Downloads page. */
export interface BuiltinOverview {
  running: boolean;
  /** Port of incoming connections; `null` through a proxy. */
  port: number | null;
  proxy: boolean;
  torrents: BuiltinTorrent[];
}

/** A file of a torrent, as its client lists it. */
export interface TorrentFile {
  index: number;
  name: string;
  size: number;
  /** 0 for a file left out. */
  priority: number;
}

/** A tracker of a torrent, `null` for what the client does not tell. */
export interface Tracker {
  /** Its address without the passkey. */
  site: string;
  state: 'working' | 'waiting' | 'error' | null;
  seeds: number | null;
  peers: number | null;
  message: string | null;
}

export type BuiltinAction = 'pause' | 'resume' | 'downloadNow' | 'share' | 'stopSharing';

export const ACTIVE_DOWNLOAD_STATES: DownloadState[] = [
  'preparing',
  'metadata',
  'queued',
  'checking',
  'downloading',
  'stalled',
  'paused',
];

// ----- Security reports -----

export type Verdict = 'running' | 'malicious' | 'suspicious' | 'nothing_detected' | 'incomplete' | 'error';

export interface Detection {
  rule: string;
  category: string;
  severity: Severity;
  evidence: Record<string, unknown> | null;
}

type SignatureStatus =
  | 'valid'
  | 'unsigned'
  | 'tampered'
  | 'revoked'
  | 'untrusted'
  | 'expired'
  | 'error'
  | 'not_checked';

export interface ExecutableReport {
  path: string;
  size: number;
  signature: { status: SignatureStatus; signer: string | null; code: number | null };
  pe: { is64Bit: boolean; isDll: boolean; packers: string[]; highEntropySections: string[] } | null;
  peError: string | null;
}

export type DefenderOutcome =
  | { status: 'clean' }
  | { status: 'threats'; names: string[] }
  | { status: 'unavailable'; reason: string }
  | { status: 'error'; message: string };

export interface StaticReportDetails {
  contentPath: string;
  filesScanned: number;
  totalSize: number;
  executables: ExecutableReport[];
  archives: { path: string; kind: string; encrypted: boolean | null; error: string | null }[];
  defender: DefenderOutcome;
  detections: Detection[];
  verdict: Verdict;
  notes: string[];
  durationMs: number;
  error?: string;
}

export interface SecurityReport {
  id: number;
  downloadId: number;
  gameId: number;
  kind: 'static' | 'sandbox';
  mode: string | null;
  verdict: Verdict;
  startedAt: number;
  finishedAt: number | null;
  detections: Detection[];
  report: Record<string, unknown> | null;
}

// ----- Installation and launch -----

export type InstallerKind =
  | 'inno_setup'
  | 'nsis'
  | 'msi'
  | 'other_installer'
  | 'zip'
  | 'seven_zip'
  | 'rar'
  | 'iso'
  | 'portable';

export type InstallMode = 'silent' | 'interactive';

type InstallPhase =
  | 'preparing'
  | 'extracting'
  | 'mounting'
  | 'installing'
  | 'installing_interactive'
  | 'waiting_elevation'
  | 'copying'
  | 'detecting'
  | 'backing_up'
  | 'restoring';

export interface InstallProgress {
  phase: InstallPhase;
  done: number;
  total: number;
  detail: string | null;
}

export interface InstallStatus {
  gameId: number;
  /** Null for the return to a previous version. */
  downloadId: number | null;
  progress: InstallProgress | null;
}

export interface InstallFinished {
  gameId: number;
  title: string;
  ok: boolean;
  cancelled: boolean;
  code: string | null;
  message: string | null;
  needsExecutable: boolean;
  /**
   * `updated`: an update or a DLC was applied; `restored`: the game is back as it was before a
   * failure; `rolled_back`: the user went back to the previous version.
   */
  outcome: 'game' | 'updated' | 'restored' | 'rolled_back';
}

export interface InstallCheck {
  staticVerdict: Verdict | null;
  sandboxVerdict: Verdict | null;
  analysisRunning: boolean;
  testRequired: boolean;
  risky: boolean;
  /** Protected archive whose password was not given yet. */
  passwordRequired: boolean;
}

export interface InstallPreview {
  downloadId: number;
  kind: InstallerKind | null;
  entry: string | null;
  silent: boolean;
  requiresAdministrator: boolean | null;
  target: string;
  targetNotEmpty: boolean;
  check: InstallCheck;
  /** What it does to the installed version of the game, when there is one. */
  installed: InstalledPreview | null;
  /** An update or a DLC of a game that is not installed. */
  needsGame: boolean;
  /** Downloaded updates and DLC that can be applied again after the game. */
  then: { downloadId: number; title: string }[];
}

/** A release newer than the installed version. */
export interface GameUpdate {
  release: Release;
  version: string | null;
  build: string | null;
  /** Several results announce this version. */
  confirmed: boolean;
  ignored: boolean;
  foundAt: number;
}

/** Updates of an installed game. */
export interface GameUpdates {
  watched: boolean;
  checkedAt: number | null;
  /** The installed version is known and can be compared. */
  comparable: boolean;
  /** The newest version first. */
  updates: GameUpdate[];
}

export interface UpdateCheck {
  /** Newest version found; null when there is none. */
  version: string | null;
  /** Indexers that did not answer. */
  unanswered: number;
}

export interface UpdateStatus {
  /** Game whose updates are searched. */
  current: number | null;
  waiting: number;
}

/** What the automatic search of the updates represents. */
export interface UpdatesOverview {
  games: number;
  indexers: number;
  weeklyRequests: number;
}

/** What an installation does to the installed version of the game. */
export interface InstalledPreview {
  /** Applied over the game (update, DLC); otherwise the game is replaced. */
  overGame: boolean;
  /** The name of the release says that it is an update or a DLC. */
  partial: boolean;
  /** Named after a DLC, the release may also hold the game: the user must tell. */
  undecided: boolean;
  /** Applied as a DLC: its version does not have to be newer than the one of the game. */
  dlc: boolean;
  version: string | null;
  releaseVersion: string | null;
  /** The release compared with the installed version. */
  relation: VersionRelation;
  /** Version the update starts from, when it is not the installed one. */
  wrongBase: string | null;
  /** Files copied over the game, when the release holds them directly. */
  files: number | null;
  replaced: number;
  /** An installer may run: the whole game is copied before. */
  mayCopy: boolean;
  gameSize: number;
  roomForCopy: boolean;
}

export type VersionRelation = 'older' | 'same' | 'newer' | 'unknown';

/** Choices of the installation window. */
export interface InstallOptions {
  mode: InstallMode;
  confirmRisk: boolean;
  /** Null: what the name of the release says. */
  overGame: boolean | null;
  /** Folder of the game that receives the files; null when it is found. */
  destination: string | null;
  /** No copy of the whole game before an installer. */
  withoutCopy: boolean;
  confirmVersion: boolean;
  /** Downloads applied once this one is installed. */
  then: number[];
}

export interface Installation {
  id: number;
  gameId: number;
  downloadId: number | null;
  path: string;
  executable: string | null;
  arguments: string | null;
  installerKind: string | null;
  installedAt: number;
  playtimeSeconds: number;
  lastPlayedAt: number | null;
  /** Installed version; both are null when it is not known. */
  version: string | null;
  build: string | null;
  /** Name of the release, GOG installation, or typed by the user. */
  versionSource: 'release' | 'gog' | 'user' | null;
}

type ComponentKind = 'base' | 'update' | 'dlc';

/** A content installed for a game. */
export interface InstalledComponent {
  id: number;
  kind: ComponentKind;
  title: string;
  version: string | null;
  build: string | null;
  dlcAppid: number | null;
  downloadId: number | null;
  installedAt: number;
}

export interface InstallationView extends Installation {
  executablePath: string | null;
  executableExists: boolean;
  folderExists: boolean;
  running: boolean;
  /** The base game, then the updates and DLC applied over it. */
  components: InstalledComponent[];
  /** The previous version, while it is kept. */
  backup: GameBackup | null;
}

/** Previous version of a game, kept after an update. */
export interface GameBackup {
  version: string | null;
  build: string | null;
  createdAt: number;
  expiresAt: number;
  size: number;
  /** The game was replaced by a complete version. */
  wholeFolder: boolean;
}

/** Space taken by the previous versions of the games. */
export interface BackupsOverview {
  games: number;
  size: number;
  retentionDays: number;
}

/** Folder of an installed game, before it is deleted. */
export interface InstalledFolder {
  path: string;
  /** Size of the folder, in bytes. */
  size: number;
  /** Inside the games folder; otherwise the user confirms the full path. */
  inGamesFolder: boolean;
  /** Installer whose uninstaller runs first (`inno_setup`, `nsis`, `msi`). */
  uninstaller: string | null;
}

/** What the uninstallation of a game will delete. */
export interface UninstallPreview extends InstalledFolder {
  /** A completed download is kept: the game can be installed again without downloading. */
  downloadKept: boolean;
}

export interface UninstallOutcome {
  /** Bytes freed. */
  freed: number;
  /** Files that could not be deleted (first ones); empty when the folder is gone. */
  left: string[];
  leftCount: number;
}

export interface ExeCandidate {
  path: string;
  relative: string;
  size: number;
  hasIcon: boolean | null;
  score: number;
  /** Arguments that start the game, for the emulator of an old game. */
  arguments: string | null;
}

export interface ExeSelection {
  candidates: ExeCandidate[];
  ambiguous: boolean;
}

export interface GameRunning {
  gameId: number;
  running: boolean;
}

// ----- Sandboxie -----

type SandboxieEdition = 'classic' | 'plus';
type SandboxieService = 'running' | 'starting' | 'stopped' | 'missing' | 'unknown';

export interface SandboxieStatus {
  installed: boolean;
  root: string | null;
  edition: SandboxieEdition | null;
  version: string | null;
  service: SandboxieService;
}

export interface BundledInstaller {
  edition: string;
  version: string;
  fileName: string;
  license: string;
}

export interface SandboxieView {
  status: SandboxieStatus;
  bundled: BundledInstaller | null;
  /** The bundled installer updates the installed version. */
  outdated: boolean;
  installing: boolean;
}

// ----- Isolated tests -----

export type TestPhase =
  | 'queued'
  | 'preparing'
  | 'elevation'
  | 'installing'
  | 'running'
  | 'idle'
  | 'analysing'
  | 'cleaning_up';

export interface TestStatus {
  reportId: number;
  downloadId: number;
  gameId: number;
  title: string;
  phase: TestPhase;
  phaseStartedAt: number;
  phaseEndsAt: number | null;
  finishRequested: boolean;
  network: NetworkMode;
}

export interface RuleDescription {
  fr: string;
  en: string;
}

export interface SandboxPhases {
  installTimeoutSecs: number;
  runSecs: number;
  idleSecs: number;
  startedAt: number;
  installStartedAt: number | null;
  installFinishedAt: number | null;
  runStartedAt: number | null;
  runFinishedAt: number | null;
  idleStartedAt: number | null;
  idleFinishedAt: number | null;
  finishedAt: number;
  /** Absent from the reports written before version 0.2.3. */
  shortened?: boolean;
  installInterrupted?: boolean;
  runActualSecs?: number | null;
  idleActualSecs?: number | null;
}

export interface ProbeResult {
  version: string;
  install: {
    steps: string;
    interactive: boolean;
    executable: string | null;
    ambiguous: boolean;
    /** Archives that gave nothing to install (0.2.3 and later). */
    skipped?: string[];
    /** Side files of the wrapping folders, not copied. */
    dropped?: string[];
    rootKept?: boolean;
  } | null;
  installError: ProbeError | null;
  runError: string | null;
  stillRunning: boolean;
  openedByInstaller?: boolean;
  endReason?: RunEndReason | null;
}

export interface ProbeFile {
  path: string;
  size: number;
}

interface ProbeError {
  code: string;
  message: string;
  path?: string | null;
  detail?: string | null;
  /** Files obtained when no executable was found (`install_no_executable`). */
  files?: ProbeFile[];
}

export type IncompleteReason =
  | 'install_interrupted'
  | 'install_failed'
  | 'no_executable'
  | 'run_failed'
  | 'not_run'
  | 'game_crashed'
  | 'game_hung'
  | 'file_too_large'
  | 'game_changed'
  | 'filter_unavailable'
  | 'filter_lost'
  | 'network_blocked'
  | 'not_started';

/** How the network of a test is blocked: closed devices, or the filter of Sandboxie. */
export type NetworkMode = 'strict' | 'filter';

/** What an update changed in the installed game, as seen from the box. */
export interface GameChanges {
  added: number;
  modified: number;
  /** Programs and libraries replaced, the first ones. */
  replacedPrograms: string[];
}

/** How the game ended during an isolated test. */
export type DiagnosticOutcome = 'ran_normally' | 'crashed' | 'hung' | 'stalled' | 'no_window' | 'closed_by_user';

export interface DiagnosticEvent {
  /** Milliseconds since the start of the game. */
  atMs: number;
  kind: 'exit' | 'hang_start' | 'hang_end' | 'no_window' | 'network_blocked' | 'crash_report' | 'capture' | 'message';
  program?: string;
  code?: number;
  /** Destination of a blocked network attempt. */
  target?: string;
  /** Message box shown by the game. */
  message?: { title: string; text: string };
}

export interface StackFrame {
  module: string;
  /** Nearest exported function. */
  function?: string;
}

interface CaptureThread {
  id: number;
  main: boolean;
  cpuMs: number;
  frames: StackFrame[];
  /** `network`, `graphics`, `platform`, `audio`, `input`, `files` or `wait`. */
  category?: string;
}

export interface DiagnosticCapture {
  reason: 'hung' | 'end' | 'crash';
  program: string;
  atMs: number;
  content?: { threads: CaptureThread[]; exception?: { code: number; frame?: StackFrame } };
  error?: string;
}

export interface LogExtract {
  /** Path of the log, user name hidden. */
  path: string;
  engine?: string;
  /** Main log of the detected engine. */
  main: boolean;
  skippedLines: number;
  text: string;
  important: { number: number; text: string }[];
}

/** Component that Microsoft distributes apart from Windows. */
export type Prerequisite = 'visual_cpp_x64' | 'visual_cpp_x86' | 'directx';

/** A component that this computer lacks, or that is older than the game. */
export interface LackingPrerequisite {
  prerequisite: Prerequisite;
  reason: 'missing' | 'outdated';
  installed?: string;
  required?: string;
}

export interface GameRequirements {
  lacking: LackingPrerequisite[];
  /** The program of the game was read; otherwise only what most games need is checked. */
  known: boolean;
  antiCheat: string | null;
}

export interface PrerequisiteProgress {
  prerequisite: Prerequisite;
  phase: 'downloading' | 'installing';
  percent: number | null;
}

/** Why a game never opened. */
export type DiagnosticCause =
  | ({ kind: 'prerequisite' } & LackingPrerequisite)
  | { kind: 'library'; name: string | null }
  | { kind: 'anti_cheat'; name: string }
  | { kind: 'message'; title: string; text: string };

/** Elements of the synthesis sentence of a diagnostic. */
export interface DiagnosticSynthesis {
  outcome: DiagnosticOutcome;
  atMs?: number;
  program?: string;
  code?: number;
  /** Crash, or start of a stall, within 10 seconds of the start. */
  startup: boolean;
  /** Duration of a temporary stall. */
  durationMs?: number;
  /** The game stopped during the stall or less than 30 seconds after it. */
  stoppedAfter: boolean;
  /** Windows service refused by the sandbox just before the freeze. */
  service?: { id?: string; name: string };
  thread?: { module: string; function?: string; category?: string };
  network: 'none' | 'coincidence' | 'probable';
  networkGapMs?: number;
  logLine?: string;
  engine?: string;
  cause?: DiagnosticCause;
}

export interface Diagnostic {
  outcome: DiagnosticOutcome;
  synthesis: DiagnosticSynthesis;
  events: DiagnosticEvent[];
  captures: DiagnosticCapture[];
  logs: LogExtract[];
}

type RunEndReason = 'duration_elapsed' | 'all_processes_exited' | 'finish_requested';

export type RegistryCategory =
  | 'autostart'
  | 'service'
  | 'security_policy'
  | 'uninstall'
  | 'file_association'
  | 'game_setting'
  | 'background'
  | 'other';

export interface RegistryChange {
  key: string;
  /** Value name (`null` for the key itself, empty for the default value). */
  value: string | null;
  data: string;
  kind: 'created' | 'modified';
  category: RegistryCategory;
  /** Rule triggered by this change. */
  detection: string | null;
}

export type NetworkRole = 'game' | 'system_tool' | 'temp_program' | 'other';

export interface NetworkAttempt {
  process: string;
  path: string;
  role: NetworkRole;
  parent: string | null;
  kind: 'dns' | 'connection' | 'blocked';
  /** Empty for an access blocked by Sandboxie (destination unknown). */
  target: string;
  port: number | null;
  count: number;
  firstSeen: number | null;
  indicator: string | null;
  directIp: boolean;
}

export interface SandboxReportDetails {
  boxName: string;
  sandboxieVersion: string | null;
  phases: SandboxPhases;
  probe: ProbeResult | null;
  errors: string[];
  collected: boolean;
  processes: { pid: number; parentPid: number; image: string; commandLine: string }[];
  processCount: number;
  filesWritten: number;
  executablesWritten: number;
  registryChanges: number;
  networkAttempts: string[];
  /** Absent from the reports written before version 0.2.3. */
  network?: NetworkAttempt[];
  registryChangesTotal?: number;
  registryChangesBackground?: number;
  registryChangesNotable?: number;
  registryEntries?: RegistryChange[];
  incomplete?: IncompleteReason | null;
  /** Files that Sandboxie refused to copy into the box. Absent before version 0.5.0. */
  filesTooLarge?: string[];
  /** Only for the test of an update or a DLC of an installed game. */
  gameChanges?: GameChanges | null;
  /** Absent from the reports written before version 0.2.5. */
  diagnostic?: Diagnostic | null;
  /** The three following fields are absent before version 0.5.1. */
  networkMode?: NetworkMode;
  /** The blocking of the network may have kept the game from running. */
  networkSuspected?: boolean;
  /** Program chosen by the user for this test. */
  chosenExecutable?: string | null;
  messages: { code: number; text: string; time?: number | null }[];
  resources: {
    peakCpuPercent: number;
    peakMemoryMb: number;
    idleCpuWithoutWindow: number;
    idleCpuProcess: string | null;
  };
  detections: Detection[];
  rules: Record<string, RuleDescription>;
  omitted: Record<string, number>;
  verdict: Verdict;
}
