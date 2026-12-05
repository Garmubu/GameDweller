import { listen } from '@tauri-apps/api/event';

import { type GameRunning, type InstallFinished, installApi, type InstallStatus } from '$lib/api';
import { t, tOr } from '$lib/i18n/index.svelte';
import { notify } from '$lib/stores/toasts.svelte';

/** Installations in progress and games running, shared by every page. */
export const installState = $state({
  installs: {} as Record<number, InstallStatus>,
  running: [] as number[],
});

export function installOf(gameId: number): InstallStatus | null {
  return installState.installs[gameId] ?? null;
}

export function isRunning(gameId: number): boolean {
  return installState.running.includes(gameId);
}

function finishedMessage(event: InstallFinished): string {
  if (event.code) {
    return tOr(`errors.${event.code}`, event.message ?? t('errors.generic'));
  }
  return event.message ?? t('errors.generic');
}

/** Loads the current state and follows the backend events. Returns the cleanup function. */
export function trackInstallations(): () => void {
  void installApi
    .status()
    .then((list) => {
      installState.installs = Object.fromEntries(list.map((status) => [status.gameId, status]));
    })
    .catch(() => {});
  void installApi
    .running()
    .then((games) => (installState.running = games))
    .catch(() => {});

  const subscriptions = [
    listen<InstallStatus>('install-progress', (event) => {
      installState.installs = { ...installState.installs, [event.payload.gameId]: event.payload };
    }),
    listen<InstallFinished>('install-finished', (event) => {
      const finished = event.payload;
      const rest = { ...installState.installs };
      delete rest[finished.gameId];
      installState.installs = rest;
      if (finished.ok) {
        notify(
          'success',
          finished.needsExecutable
            ? t('install.finishedChoose', { title: finished.title })
            : t('install.finished', { title: finished.title }),
        );
      } else if (finished.cancelled) {
        notify('info', t('install.cancelled', { title: finished.title }));
      } else {
        notify('error', t('install.failed', { title: finished.title, error: finishedMessage(finished) }), {
          durationMs: 0,
        });
      }
    }),
    listen<GameRunning>('game-running', (event) => {
      const { gameId, running } = event.payload;
      const others = installState.running.filter((id) => id !== gameId);
      installState.running = running ? [...others, gameId] : others;
    }),
  ];
  return () => {
    for (const subscription of subscriptions) {
      void subscription.then((stop) => stop());
    }
  };
}
