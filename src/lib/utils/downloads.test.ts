import { describe, expect, it } from 'vitest';

import { builtinActions, builtinShown } from './downloads';

const torrent = { state: 'waiting' as const, done: 25, size: 100, finishedAt: null, rank: 2 };

describe('builtinShown', () => {
  it('shows the torrent of the integrated client', () => {
    expect(builtinShown({ state: 'queued', progress: 0 }, torrent)).toEqual({ state: 'waiting', progress: 0.25 });
    expect(builtinShown({ state: 'completed', progress: 1 }, { ...torrent, state: 'seeding', finishedAt: 1 })).toEqual({
      state: 'seeding',
      progress: 1,
    });
  });

  it('keeps what only GameDweller knows', () => {
    expect(builtinShown({ state: 'blocked', progress: 0 }, torrent).state).toBe('blocked');
    expect(builtinShown({ state: 'downloading', progress: 0.5 }, undefined)).toEqual({
      state: 'downloading',
      progress: 0.5,
    });
  });
});

describe('builtinActions', () => {
  it('offers the queue actions to an unfinished download', () => {
    expect(builtinActions(torrent)).toMatchObject({ pause: true, resume: false, downloadNow: true, share: false });
    expect(builtinActions({ ...torrent, rank: 1 }).downloadNow).toBe(false);
    expect(builtinActions({ ...torrent, state: 'paused', rank: null })).toMatchObject({
      resume: true,
      downloadNow: true,
    });
  });

  it('offers to stop or restart the sharing of a finished one', () => {
    expect(builtinActions({ state: 'seeding', rank: null, finishedAt: 1 }).stopSharing).toBe(true);
    expect(builtinActions({ state: 'completed', rank: null, finishedAt: 1 }).share).toBe(true);
  });
});
