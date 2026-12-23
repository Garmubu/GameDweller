import type { BuiltinState, BuiltinTorrent, Download, DownloadState } from '$lib/api';

import { formatBytes, formatDuration, type Locale } from './format';

export type ShownState = DownloadState | BuiltinState;

/** Filters of the Downloads page: a download belongs to exactly one, besides all of them. */
export const DOWNLOAD_GROUPS = ['downloading', 'seeding', 'paused', 'completed', 'error'] as const;
export type DownloadGroup = (typeof DOWNLOAD_GROUPS)[number];

/** A download as the table shows it: `null` for what is not told, or means nothing now. */
export interface DownloadRow {
  download: Download;
  /** Its torrent in the integrated client. */
  torrent: BuiltinTorrent | undefined;
  state: ShownState;
  group: DownloadGroup;
  progress: number;
  size: number | null;
  /** Something is still to be received. */
  unfinished: boolean;
  /** Its peers and its speeds mean something. */
  running: boolean;
  seeds: number | null;
  peers: number | null;
  swarmSeeds: number | null;
  swarmPeers: number | null;
  downloadSpeed: number | null;
  uploadSpeed: number | null;
  /** `null` when unknown. */
  etaSeconds: number | null;
  ratio: number | null;
  error: string | null;
  /** Error of the trackers, when nobody is found. */
  warning: string | null;
}

/** Download states that the torrent client cannot tell. */
const OWN_STATES: readonly DownloadState[] = ['preparing', 'blocked', 'missing'];
/** States in which the peers and the speeds of a torrent mean something. */
const RUNNING: readonly ShownState[] = ['metadata', 'downloading', 'stalled', 'seeding'];

function groupOf(state: ShownState, finished: boolean): DownloadGroup {
  switch (state) {
    case 'error':
    case 'blocked':
    case 'missing':
      return 'error';
    case 'paused':
    case 'seeding':
    case 'completed':
      return state;
    default:
      return finished ? 'seeding' : 'downloading';
  }
}

/** Row of a download, completed by its torrent when the integrated client has it. */
export function downloadRow(download: Download, torrent?: BuiltinTorrent): DownloadRow {
  const told = torrent && !OWN_STATES.includes(download.state) ? torrent : undefined;
  const state = told?.state ?? download.state;
  const finished = torrent ? torrent.finishedAt !== null : download.state === 'completed';
  const running = RUNNING.includes(state);
  const source = torrent ?? download;
  const whileRunning = (value: number | null) => (running ? value : null);
  const row = {
    download,
    torrent,
    state,
    group: groupOf(state, finished),
    progress: finished ? 1 : told ? (told.size > 0 ? told.done / told.size : 0) : download.progress,
    size: torrent?.size || download.totalSize,
    unfinished: !finished,
    running,
    seeds: whileRunning(source.seeds),
    peers: whileRunning(source.peers),
    swarmSeeds: whileRunning(source.swarmSeeds),
    swarmPeers: whileRunning(source.swarmPeers),
    downloadSpeed: finished ? null : whileRunning(source.downloadSpeed),
    uploadSpeed: whileRunning(source.uploadSpeed),
    etaSeconds: finished ? null : whileRunning(source.etaSeconds),
    ratio: source.ratio,
    error: download.error ?? torrent?.error ?? null,
  };
  const alone = running && !row.seeds && !row.peers;
  return { ...row, warning: alone ? (torrent?.trackerError ?? null) : null };
}

/** What can be asked of a torrent of the integrated client. */
export function builtinActions(torrent: Pick<BuiltinTorrent, 'state' | 'rank' | 'finishedAt'>) {
  const finished = torrent.finishedAt !== null;
  const stopped = torrent.state === 'paused' || torrent.state === 'error';
  return {
    pause: !finished && !stopped,
    resume: !finished && stopped,
    downloadNow: !finished && (torrent.rank === null || torrent.rank > 1),
    share: finished && torrent.state !== 'seeding',
    stopSharing: finished && torrent.state === 'seeding',
  };
}

/** An installed game whose downloaded files only serve to share them. */
export function hasSharedFiles(row: DownloadRow): boolean {
  return row.download.installed && row.torrent !== undefined && !row.unfinished;
}

// ----- Cells -----

const NONE = '—';

/** Peers connected, then announced by the trackers: `3 (120)`. */
export function formatSwarm(connected: number | null, announced: number | null): string {
  if (connected === null && announced === null) return NONE;
  // the trackers can be late on the peers already connected
  const total = announced === null ? NONE : Math.max(announced, connected ?? 0);
  return `${connected ?? NONE} (${total})`;
}

/** Speed of a running torrent: 0 is told, unlike an unknown speed. */
export function formatRate(bytesPerSecond: number | null, locale: Locale): string {
  return bytesPerSecond === null ? NONE : `${formatBytes(bytesPerSecond, locale)}/s`;
}

export function formatRatio(ratio: number | null, locale: Locale): string {
  return ratio === null
    ? NONE
    : ratio.toLocaleString(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

/** `42,3 %`, never 100 % before the end. */
export function formatProgress(progress: number, locale: Locale): string {
  return `${(Math.floor(progress * 1000) / 10).toLocaleString(locale)} %`;
}

/** Time left, `∞` while it is unknown. */
export function formatTimeLeft(row: Pick<DownloadRow, 'unfinished' | 'running' | 'etaSeconds'>): string {
  if (!row.unfinished || !row.running) return NONE;
  return row.etaSeconds === null ? '∞' : formatDuration(row.etaSeconds);
}

// ----- Order -----

export const DOWNLOAD_COLUMNS = [
  'name',
  'size',
  'progress',
  'state',
  'seeds',
  'peers',
  'downloadSpeed',
  'uploadSpeed',
  'timeLeft',
  'ratio',
] as const;
export type DownloadColumn = (typeof DOWNLOAD_COLUMNS)[number];

/** Column the table is sorted by; `null` for the default order. */
export interface DownloadSort {
  column: DownloadColumn | null;
  descending: boolean;
}

/** A click on a header sorts, a second one reverses, a third one gives the default order back. */
export function nextSort(sort: DownloadSort, column: DownloadColumn): DownloadSort {
  // the largest first, except for the names, the states and the time left
  const first = !['name', 'state', 'timeLeft'].includes(column);
  if (sort.column !== column) return { column, descending: first };
  return sort.descending === first ? { column, descending: !first } : { column: null, descending: false };
}

function sortValue(
  row: DownloadRow,
  column: DownloadColumn,
  stateLabel: (state: ShownState) => string,
): string | number | null {
  switch (column) {
    case 'name':
      return row.download.gameTitle;
    case 'state':
      return stateLabel(row.state);
    case 'timeLeft':
      return row.unfinished && row.running ? (row.etaSeconds ?? Infinity) : null;
    default:
      return row[column];
  }
}

/**
 * Sorted copy of the rows; what is not told comes last in both directions. By default: what
 * is being downloaded (in queue order), then what waits for the user, then the finished
 * ones, the most recent first.
 */
export function sortRows(
  rows: readonly DownloadRow[],
  sort: DownloadSort,
  stateLabel: (state: ShownState) => string,
  locale: Locale,
): DownloadRow[] {
  const recent = (a: DownloadRow, b: DownloadRow) => b.download.id - a.download.id;
  const { column, descending } = sort;
  if (column === null) {
    const place = (row: DownloadRow) =>
      row.group === 'downloading' ? 0 : row.group === 'paused' || row.group === 'error' ? 1 : 2;
    const rank = (row: DownloadRow) => row.torrent?.rank ?? 0;
    return [...rows].sort((a, b) => place(a) - place(b) || rank(a) - rank(b) || recent(a, b));
  }
  return [...rows].sort((a, b) => {
    const x = sortValue(a, column, stateLabel);
    const y = sortValue(b, column, stateLabel);
    if (x === null || y === null) return Number(x === null) - Number(y === null) || recent(a, b);
    const order =
      typeof x === 'string' && typeof y === 'string'
        ? x.localeCompare(y, locale, { numeric: true, sensitivity: 'base' })
        : x === y
          ? 0
          : x < y
            ? -1
            : 1;
    return (descending ? -order : order) || recent(a, b);
  });
}
