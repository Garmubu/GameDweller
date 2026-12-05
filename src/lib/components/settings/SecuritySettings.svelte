<script lang="ts">
  import type { AppSettings } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import Toggle from '$lib/components/Toggle.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  import SandboxieCard from './SandboxieCard.svelte';

  let confirmUntested = $state(false);

  async function save(patch: Partial<AppSettings>) {
    try {
      await saveSettings(patch);
      notify('success', t('common.saved'));
    } catch (error) {
      notify('error', errorMessage(error));
    }
  }

  function toggleUntested(enabled: boolean) {
    if (enabled) {
      confirmUntested = true;
    } else {
      void save({ allowInstallWithoutTest: false });
    }
  }

  type DurationKey = 'sandboxInstallTimeoutSecs' | 'sandboxRunSecs' | 'sandboxIdleSecs';

  const durations: { key: DurationKey; min: number; max: number }[] = [
    { key: 'sandboxInstallTimeoutSecs', min: 1, max: 240 },
    { key: 'sandboxRunSecs', min: 1, max: 60 },
    { key: 'sandboxIdleSecs', min: 0, max: 60 },
  ];

  function saveDuration(key: DurationKey, minutes: number, min: number, max: number) {
    if (!Number.isFinite(minutes)) return;
    const clamped = Math.min(max, Math.max(min, Math.round(minutes)));
    const patch: Partial<AppSettings> = {};
    patch[key] = clamped * 60;
    void save(patch);
  }
</script>

<div class="space-y-6">
  <SandboxieCard />

  <section class="card space-y-4 p-6">
    <h2 class="font-semibold">{t('settings.security.durations')}</h2>
    <p class="text-sm text-muted">{t('settings.security.durationsHelp')}</p>
    <div class="grid gap-4 sm:grid-cols-3">
      {#each durations as duration (duration.key)}
        <div>
          <label class="label" for={duration.key}>{t(`settings.security.${duration.key}`)}</label>
          <div class="flex items-center gap-2">
            <input
              id={duration.key}
              class="input w-24"
              type="number"
              min={duration.min}
              max={duration.max}
              value={Math.round(appState.settings[duration.key] / 60)}
              onchange={(event) =>
                saveDuration(duration.key, event.currentTarget.valueAsNumber, duration.min, duration.max)}
            />
            <span class="text-sm text-muted">{t('settings.security.minutes')}</span>
          </div>
        </div>
      {/each}
    </div>
  </section>

  <section class="card space-y-3 p-6">
    <div class="flex items-start justify-between gap-6">
      <div>
        <h2 class="font-semibold">{t('settings.security.allowUntested')}</h2>
        <p class="mt-1 text-sm text-muted">{t('settings.security.allowUntestedHelp')}</p>
      </div>
      <Toggle
        checked={appState.settings.allowInstallWithoutTest}
        label={t('settings.security.allowUntested')}
        onchange={toggleUntested}
      />
    </div>
    {#if appState.settings.allowInstallWithoutTest}
      <p class="rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">{t('settings.security.untestedEnabled')}</p>
    {/if}
  </section>
</div>

<ConfirmDialog
  open={confirmUntested}
  title={t('settings.security.allowUntestedTitle')}
  message={t('settings.security.allowUntestedWarning')}
  confirmLabel={t('settings.security.allowUntestedConfirm')}
  danger
  onconfirm={() => {
    confirmUntested = false;
    void save({ allowInstallWithoutTest: true });
  }}
  oncancel={() => (confirmUntested = false)}
/>
