<script lang="ts">
  import type { SandboxReportDetails } from '$lib/api';
  import { t, tOr } from '$lib/i18n/index.svelte';
  import { formatDuration } from '$lib/utils/format';

  interface Props {
    details: SandboxReportDetails;
  }

  let { details }: Props = $props();

  function span(start: number | null, end: number | null): string {
    return start !== null && end !== null ? formatDuration(Math.round((end - start) / 1000)) : '—';
  }

  const stats = $derived([
    { label: t('test.stats.processes'), value: details.processCount },
    { label: t('test.stats.files'), value: details.filesWritten },
    { label: t('test.stats.executables'), value: details.executablesWritten },
    { label: t('test.stats.registry'), value: details.registryChanges },
    { label: t('test.stats.network'), value: details.networkAttempts.length },
  ]);
  const install = $derived(details.probe?.install ?? null);
  const installError = $derived(details.probe?.installError ?? null);
</script>

<div class="space-y-5 text-sm">
  <div class="grid grid-cols-5 gap-3">
    {#each stats as stat (stat.label)}
      <div class="rounded-lg bg-elevated px-3 py-2">
        <div class="text-xs text-subtle">{stat.label}</div>
        <div class="font-semibold tabular-nums">{stat.value}</div>
      </div>
    {/each}
  </div>

  <dl class="grid grid-cols-[12rem_1fr] gap-x-4 gap-y-1.5">
    <dt class="text-muted">{t('test.installation')}</dt>
    <dd>
      {#if install}
        {install.steps
          .split('+')
          .map((step) => tOr(`installerKind.${step}`, step))
          .join(' → ')}
        {#if install.interactive}<span class="chip ml-1">{t('install.modes.interactive')}</span>{/if}
      {:else if installError}
        <span class="text-warning">{tOr(`errors.${installError.code}`, installError.message)}</span>
      {:else}
        —
      {/if}
    </dd>
    {#if install?.executable}
      <dt class="text-muted">{t('test.launched')}</dt>
      <dd class="font-mono text-xs break-all">{install.executable}</dd>
    {/if}
    <dt class="text-muted">{t('test.durations')}</dt>
    <dd>
      {t('test.phase.installing')}
      {span(details.phases.installStartedAt, details.phases.installFinishedAt)} · {t('test.phase.running')}
      {span(details.phases.runStartedAt, details.phases.runFinishedAt)} · {t('test.phase.idle')}
      {span(details.phases.idleStartedAt, details.phases.idleFinishedAt)}
    </dd>
    <dt class="text-muted">{t('test.resources')}</dt>
    <dd>
      {t('test.resourcesValue', {
        cpu: Math.round(details.resources.peakCpuPercent),
        memory: Math.round(details.resources.peakMemoryMb),
        idle: Math.round(details.resources.idleCpuWithoutWindow),
      })}
    </dd>
    <dt class="text-muted">Sandboxie</dt>
    <dd>{details.sandboxieVersion ?? '—'} · {details.boxName}</dd>
    {#if !details.collected}
      <dt class="text-muted">{t('test.collector')}</dt>
      <dd class="text-warning">{t('test.collectorMissing')}</dd>
    {/if}
  </dl>

  {#if details.networkAttempts.length > 0}
    <div>
      <h4 class="label">{t('test.networkAttempts')}</h4>
      <ul class="space-y-0.5 font-mono text-xs">
        {#each details.networkAttempts.slice(0, 30) as attempt (attempt)}
          <li>{attempt}</li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if details.messages.length > 0}
    <div>
      <h4 class="label">{t('test.messages')}</h4>
      <ul class="space-y-0.5 font-mono text-xs">
        {#each details.messages.slice(0, 30) as message, index (index)}
          <li class="break-all">{message.text}</li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if details.processes.length > 0}
    <details>
      <summary class="label cursor-pointer">{t('test.processes', { count: details.processCount })}</summary>
      <ul class="mt-2 max-h-64 space-y-1 overflow-y-auto font-mono text-xs">
        {#each details.processes as process (process.pid)}
          <li class="break-all"><span class="text-muted">{process.pid}</span> {process.commandLine || process.image}</li>
        {/each}
      </ul>
    </details>
  {/if}

  {#if details.errors.length > 0}
    <div>
      <h4 class="label">{t('test.errors')}</h4>
      <ul class="space-y-0.5 text-xs text-warning">
        {#each details.errors as error, index (index)}
          <li class="break-all">{error}</li>
        {/each}
      </ul>
    </div>
  {/if}
</div>
