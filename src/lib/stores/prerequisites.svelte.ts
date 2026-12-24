import { type Prerequisite, type PrerequisiteProgress, prerequisitesApi } from '$lib/api';
import { onEvent } from '$lib/api/events';
import { t } from '$lib/i18n/index.svelte';
import { notify, notifyError } from '$lib/stores/toasts.svelte';

/** Component of Windows being installed, shared by every page. */
const installState = $state({ progress: null as PrerequisiteProgress | null });

export function prerequisiteProgress(): PrerequisiteProgress | null {
  return installState.progress;
}

/** Installs a component from the site of Microsoft. Returns whether it was installed. */
export async function installPrerequisite(prerequisite: Prerequisite): Promise<boolean> {
  try {
    const outcome = await prerequisitesApi.install(prerequisite);
    const name = t(`prerequisites.names.${prerequisite}`);
    if (outcome === 'restart_needed') {
      notify('info', t('prerequisites.restartNeeded', { name }), { durationMs: 0 });
    } else {
      notify('success', t('prerequisites.installed', { name }));
    }
    return true;
  } catch (err) {
    notifyError(err, { durationMs: 0 });
    return false;
  }
}

/** Loads the current state and follows the backend events. Returns the cleanup function. */
export function trackPrerequisites(): () => void {
  void prerequisitesApi
    .progress()
    .then((progress) => (installState.progress = progress))
    .catch(() => {});
  return onEvent('prerequisites-changed', (progress) => (installState.progress = progress));
}
