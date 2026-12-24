import { describe, expect, it } from 'vitest';

import type { BuiltinTorrent, Download } from '$lib/api';

import {
  builtinActions,
  type DownloadRow,
  downloadRow,
  type DownloadSort,
  formatProgress,
  formatRate,
  formatRatio,
  formatSwarm,
  formatTimeLeft,
  hasSharedFiles,
  nextSort,
  sortRows,
} from './downloads';

function download(values: Partial<Download> = {}): Download {
  return {
    id: 1,
    releaseId: 1,
    releaseTitle: 'Game-GRP',
    releaseType: 'full',
    gameId: 1,
    gameTitle: 'Game',
    gameCover: null,
    clientId: 1,
    clientHash: 'abc',
    savePath: null,
    contentPath: null,
    state: 'downloading',
    progress: 0.5,
    downloadSpeed: 1000,
    etaSeconds: 60,
    totalSize: 100,
    excludedFiles: [],
    fileFindings: [],
    error: null,
    protection: null,
    passwordNote: null,
    createdAt: 1,
    updatedAt: 1,
    completedAt: null,
    indexer: null,
    installed: false,
    integrated: false,
    uploadSpeed: 10,
    ratio: 0.1,
    seeds: 3,
    peers: 5,
    swarmSeeds: 120,
    swarmPeers: null,
    ...values,
  };
}

function torrent(values: Partial<BuiltinTorrent> = {}): BuiltinTorrent {
  return {
    infoHash: 'abc',
    state: 'downloading',
    rank: 1,
    size: 100,
    done: 25,
    downloadSpeed: 2000,
    uploadSpeed: 20,
    etaSeconds: 30,
    uploaded: 10,
    ratio: 0.2,
    seeds: 4,
    peers: 6,
    swarmSeeds: 80,
    swarmPeers: 9,
    trackerError: null,
    private: false,
    folder: 'D:\\Downloads',
    addedAt: 1,
    finishedAt: null,
    error: null,
    ...values,
  };
}

describe('downloadRow', () => {
  it('shows what the torrent client tells', () => {
    expect(downloadRow(download())).toMatchObject({
      state: 'downloading',
      group: 'downloading',
      progress: 0.5,
      size: 100,
      seeds: 3,
      peers: 5,
      swarmSeeds: 120,
      swarmPeers: null,
      downloadSpeed: 1000,
      uploadSpeed: 10,
      etaSeconds: 60,
      ratio: 0.1,
    });
  });

  it('prefers what the integrated client says now', () => {
    const row = downloadRow(download({ state: 'queued', integrated: true }), torrent());
    expect(row).toMatchObject({ state: 'downloading', progress: 0.25, seeds: 4, swarmSeeds: 80, ratio: 0.2 });
    const seeding = torrent({ state: 'seeding', rank: null, finishedAt: 1, seeds: 0, peers: 2 });
    expect(downloadRow(download({ state: 'completed', progress: 1 }), seeding)).toMatchObject({
      state: 'seeding',
      group: 'seeding',
      progress: 1,
      unfinished: false,
      peers: 2,
      downloadSpeed: null,
      uploadSpeed: 20,
      etaSeconds: null,
    });
  });

  it('keeps what only GameDweller knows', () => {
    expect(downloadRow(download({ state: 'blocked', progress: 0 }), torrent())).toMatchObject({
      state: 'blocked',
      group: 'error',
      progress: 0,
      seeds: null,
    });
  });

  it('tells nothing of the peers of a torrent that does not run', () => {
    const nothing = { seeds: null, peers: null, swarmSeeds: null, downloadSpeed: null, uploadSpeed: null };
    expect(downloadRow(download({ state: 'paused' }))).toMatchObject({ group: 'paused', ...nothing });
    const waiting = torrent({ state: 'waiting', rank: 2 });
    expect(downloadRow(download({ state: 'queued' }), waiting)).toMatchObject({ group: 'downloading', ...nothing });
  });

  it('shows the error of the trackers only when nobody is found', () => {
    const failing = { trackerError: 'refused', seeds: 0, peers: 0 };
    expect(downloadRow(download(), torrent(failing)).warning).toBe('refused');
    expect(downloadRow(download(), torrent({ ...failing, peers: 1 })).warning).toBeNull();
    expect(downloadRow(download(), torrent({ ...failing, state: 'paused' })).warning).toBeNull();
  });

  it('offers to delete the shared files of an installed game only', () => {
    const finished = torrent({ state: 'completed', finishedAt: 1 });
    expect(hasSharedFiles(downloadRow(download({ installed: true }), finished))).toBe(true);
    expect(hasSharedFiles(downloadRow(download(), finished))).toBe(false);
    expect(hasSharedFiles(downloadRow(download({ installed: true }), torrent()))).toBe(false);
    expect(hasSharedFiles(downloadRow(download({ installed: true, state: 'completed' })))).toBe(false);
  });
});

describe('builtinActions', () => {
  const queued = { state: 'waiting' as const, finishedAt: null, rank: 2 };

  it('offers the queue actions to an unfinished download', () => {
    expect(builtinActions(queued)).toMatchObject({ pause: true, resume: false, downloadNow: true, share: false });
    expect(builtinActions({ ...queued, rank: 1 }).downloadNow).toBe(false);
    expect(builtinActions({ ...queued, state: 'paused', rank: null })).toMatchObject({
      resume: true,
      downloadNow: true,
    });
  });

  it('offers to stop or restart the sharing of a finished one', () => {
    expect(builtinActions({ state: 'seeding', rank: null, finishedAt: 1 }).stopSharing).toBe(true);
    expect(builtinActions({ state: 'completed', rank: null, finishedAt: 1 }).share).toBe(true);
  });
});

describe('cells', () => {
  it('writes the peers connected, then announced', () => {
    expect(formatSwarm(3, 120)).toBe('3 (120)');
    expect(formatSwarm(3, null)).toBe('3 (—)');
    // connected before the tracker counts them
    expect(formatSwarm(3, 1)).toBe('3 (3)');
    expect(formatSwarm(null, 120)).toBe('— (120)');
    expect(formatSwarm(null, null)).toBe('—');
  });

  it('writes the progress, 100 % at the end only', () => {
    expect(formatProgress(0.4239, 'fr')).toBe('42,3 %');
    expect(formatProgress(0.99999, 'en')).toBe('99.9 %');
    expect(formatProgress(1, 'en')).toBe('100 %');
  });

  it('tells 0 from unknown', () => {
    expect(formatRate(0, 'en').replace(/\s/g, ' ')).toBe('0 B/s');
    expect(formatRate(null, 'en')).toBe('—');
    expect(formatRatio(0, 'en')).toBe('0.00');
    expect(formatRatio(null, 'en')).toBe('—');
    expect(formatTimeLeft({ unfinished: true, running: true, etaSeconds: 60 })).toBe('1 min');
    expect(formatTimeLeft({ unfinished: true, running: true, etaSeconds: null })).toBe('∞');
    expect(formatTimeLeft({ unfinished: true, running: false, etaSeconds: null })).toBe('—');
    expect(formatTimeLeft({ unfinished: false, running: true, etaSeconds: null })).toBe('—');
  });
});

describe('order', () => {
  const order = (rows: DownloadRow[], sort: DownloadSort) =>
    sortRows(rows, sort, (state) => state, 'en').map((row) => row.download.id);

  it('puts the active download first, then the queue, then the finished ones', () => {
    const rows = [
      downloadRow(download({ id: 1, state: 'completed' })),
      downloadRow(download({ id: 2, state: 'paused' })),
      downloadRow(download({ id: 3 }), torrent({ state: 'waiting', rank: 2 })),
      downloadRow(download({ id: 4 }), torrent()),
      downloadRow(download({ id: 5, state: 'completed' })),
    ];
    expect(order(rows, { column: null, descending: false })).toEqual([4, 3, 2, 5, 1]);
  });

  it('sorts by a column, what is not told last in both directions', () => {
    const rows = [
      downloadRow(download({ id: 1, seeds: 2, gameTitle: 'game 10' })),
      downloadRow(download({ id: 2, seeds: null, gameTitle: 'Game 9' })),
      downloadRow(download({ id: 3, seeds: 7, gameTitle: 'Écho', etaSeconds: null })),
    ];
    expect(order(rows, { column: 'seeds', descending: true })).toEqual([3, 1, 2]);
    expect(order(rows, { column: 'seeds', descending: false })).toEqual([1, 3, 2]);
    expect(order(rows, { column: 'name', descending: false })).toEqual([3, 2, 1]);
    // an unknown time is the longest
    expect(order(rows, { column: 'timeLeft', descending: false })).toEqual([2, 1, 3]);
  });

  it('sorts, reverses, then gives the default order back', () => {
    const none: DownloadSort = { column: null, descending: false };
    const first = nextSort(none, 'seeds');
    expect(first).toEqual({ column: 'seeds', descending: true });
    const second = nextSort(first, 'seeds');
    expect(second).toEqual({ column: 'seeds', descending: false });
    expect(nextSort(second, 'seeds')).toEqual(none);
    expect(nextSort(first, 'name')).toEqual({ column: 'name', descending: false });
  });
});
