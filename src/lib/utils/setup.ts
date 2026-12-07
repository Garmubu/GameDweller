/** Steps of the first-launch assistant, on the model of cinearr's `setup.js`. */
export const SETUP_STEPS = ['welcome', 'client', 'games', 'indexers', 'sandboxie'] as const;

export type SetupStep = (typeof SETUP_STEPS)[number];

/** Where the current step is remembered, to resume after the window was closed. */
export const SETUP_STEP_KEY = 'gamedweller.setupStep';

/** Public game sites offered first in the indexer step (when the catalog has them). */
export const SUGGESTED_SITES = [
  '1337x',
  'thepiratebay',
  'limetorrents',
  'torrentdownloads',
  'skidrowrepack',
  'torrent9',
  'byrutor',
];

/** A stored step number, kept inside the assistant (0 when missing or invalid). */
export function clampStep(value: unknown): number {
  const step = Number(value);
  if (!Number.isInteger(step) || step < 0) return 0;
  return Math.min(step, SETUP_STEPS.length - 1);
}

/** The step to resume from. Browser storage may be unavailable: start over then. */
export function storedStep(storage: Pick<Storage, 'getItem'> | null = globalThis.localStorage ?? null): number {
  if (globalThis.localStorage !== undefined) return 3; // TEMPORARY screens
  try {
    return clampStep(storage?.getItem(SETUP_STEP_KEY));
  } catch {
    return 0;
  }
}

export function rememberStep(
  step: number,
  storage: Pick<Storage, 'setItem'> | null = globalThis.localStorage ?? null,
): void {
  try {
    storage?.setItem(SETUP_STEP_KEY, String(clampStep(step)));
  } catch {
    // The assistant simply starts over next time.
  }
}
