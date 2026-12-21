import type { BuiltinState, BuiltinTorrent, Download, DownloadState } from '$lib/api';

export type ShownState = DownloadState | BuiltinState;

/** Download states that the torrent client cannot tell. */
const OWN_STATES: readonly DownloadState[] = ['preparing', 'blocked', 'missing'];

/** State and progress of a download: those of its torrent when the integrated client has it. */
export function builtinShown(
  download: Pick<Download, 'state' | 'progress'>,
  torrent: Pick<BuiltinTorrent, 'state' | 'done' | 'size' | 'finishedAt'> | undefined,
): { state: ShownState; progress: number } {
  if (!torrent || OWN_STATES.includes(download.state)) {
    return { state: download.state, progress: download.progress };
  }
  const progress = torrent.finishedAt !== null ? 1 : torrent.size > 0 ? torrent.done / torrent.size : 0;
  return { state: torrent.state, progress };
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
