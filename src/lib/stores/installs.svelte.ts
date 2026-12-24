import { type InstallFinished, installApi, type InstallStatus } from '$lib/api';
import { onEvent } from '$lib/api/events';
import { t, tOr } from '$lib/i18n/index.svelte';
import { notify } from '$lib/stores/toasts.svelte';

/** Installations in progress and games running, shared by every page. */
const installState = $state({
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
    onEvent('install-progress', (status) => {
      installState.installs = { ...installState.installs, [status.gameId]: status };
    }),
    onEvent('install-finished', (finished) => {
      const rest = { ...installState.installs };
      delete rest[finished.gameId];
      installState.installs = rest;
      if (finished.outcome === 'rolled_back') {
        // a failure is shown where it was asked for
        if (finished.ok) notify('success', t('update.rolledBack', { title: finished.title }));
      } else if (finished.ok) {
        notify(
          'success',
          finished.needsExecutable
            ? t('install.finishedChoose', { title: finished.title })
            : t(finished.outcome === 'updated' ? 'update.finished' : 'install.finished', { title: finished.title }),
        );
      } else if (finished.cancelled) {
        notify('info', t('install.cancelled', { title: finished.title }));
      } else {
        const failed = t('install.failed', { title: finished.title, error: finishedMessage(finished) });
        notify('error', finished.outcome === 'restored' ? `${failed} ${t('update.restored')}` : failed, {
          durationMs: 0,
        });
      }
    }),
    onEvent('game-running', ({ gameId, running }) => {
      const others = installState.running.filter((id) => id !== gameId);
      installState.running = running ? [...others, gameId] : others;
    }),
  ];
  return () => {
    for (const stop of subscriptions) stop();
  };
}
