<script lang="ts">
  import type { SandboxReportDetails } from '$lib/api';
  import { getLocale, t, tOr } from '$lib/i18n/index.svelte';
  import { engineName } from '$lib/utils/diagnostic';
  import { formatBytes, formatDuration } from '$lib/utils/format';
  import { groupNetworkAttempts, networkAttemptCount } from '$lib/utils/network';

  import DiagnosticSection from './DiagnosticSection.svelte';
  import RegistryChanges from './RegistryChanges.svelte';

  interface Props {
    details: SandboxReportDetails;
  }

  let { details }: Props = $props();

  function span(start: number | null, end: number | null): string {
    return start !== null && end !== null ? formatDuration(Math.round((end - start) / 1000)) : '—';
  }

  const registryNotable = $derived(details.registryChangesNotable ?? details.registryChanges);
  const registryTotal = $derived(details.registryChangesTotal ?? details.registryChanges);

  const stats: { label: string; value: number; detail?: string; title?: string }[] = $derived([
    { label: t('test.stats.processes'), value: details.processCount },
    { label: t('test.stats.files'), value: details.filesWritten },
    { label: t('test.stats.executables'), value: details.executablesWritten },
    {
      label: t('test.stats.registry'),
      value: registryNotable,
      detail: registryTotal !== registryNotable ? t('test.registry.total', { count: registryTotal }) : undefined,
      title: t('test.registry.help'),
    },
    {
      label: t('test.stats.network'),
      value: details.network ? networkAttemptCount(details.network) : details.networkAttempts.length,
    },
  ]);
  const install = $derived(details.probe?.install ?? null);
  const installError = $derived(details.probe?.installError ?? null);
  const endReason = $derived(details.probe?.endReason ?? null);
  const networkGroups = $derived(groupNetworkAttempts(details.network ?? []));
  const engine = $derived(details.diagnostic?.synthesis.engine ?? null);
  const installedFiles = $derived(installError?.files ?? []);
  const diagnostic = $derived(
    details.diagnostic && details.diagnostic.outcome !== 'ran_normally' ? details.diagnostic : null,
  );
</script>

<div class="space-y-5 text-sm">
  {#if diagnostic}
    <DiagnosticSection
      {diagnostic}
      synthesisShown={details.incomplete === 'game_crashed' || details.incomplete === 'game_hung'}
    />
  {/if}

  {#if details.phases.shortened && !details.phases.installInterrupted}
    <div class="rounded-lg bg-warning/10 px-3 py-2 text-xs text-warning">
      <p class="font-medium">
        {t('test.shortened', {
          run: formatDuration(details.phases.runActualSecs ?? 0),
          planned: formatDuration(details.phases.runSecs),
        })}
      </p>
      <p class="mt-0.5">{t('test.finishHelp')}</p>
    </div>
  {/if}

  <div class="grid grid-cols-5 gap-3">
    {#each stats as stat (stat.label)}
      <div class="rounded-lg bg-elevated px-3 py-2" title={stat.title}>
        <div class="text-xs text-subtle">{stat.label}</div>
        <div class="font-semibold tabular-nums">
          {stat.value}
          {#if stat.detail}<span class="text-xs font-normal text-subtle">{stat.detail}</span>{/if}
        </div>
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
        {#each install.skipped ?? [] as name (name)}
          <p class="text-xs text-muted">{t('test.skippedArchive', { name })}</p>
        {/each}
        {#if install.dropped?.length}
          <p class="text-xs text-muted" title={install.dropped.join('\n')}>
            {t('test.droppedFiles', { count: install.dropped.length })}
          </p>
        {/if}
        {#if install.rootKept}<p class="text-xs text-warning">{t('test.rootKept')}</p>{/if}
      {:else if installError}
        <span class="text-warning">{tOr(`errors.${installError.code}`, installError.message)}</span>
      {:else}
        —
      {/if}
    </dd>
    {#if details.gameChanges}
      <dt class="text-muted">{t('test.gameChanges.title')}</dt>
      <dd>
        {t('test.gameChanges.summary', { added: details.gameChanges.added, modified: details.gameChanges.modified })}
        {#if details.gameChanges.replacedPrograms.length > 0}
          <p class="text-xs text-muted">
            {t('test.gameChanges.programs')}
            <span class="font-mono break-all">{details.gameChanges.replacedPrograms.join(', ')}</span>
          </p>
        {/if}
        <p class="text-xs text-muted">{t('test.gameChanges.help')}</p>
      </dd>
    {/if}
    {#if details.filesTooLarge?.length}
      <dt class="text-muted">{t('test.filesTooLarge')}</dt>
      <dd class="font-mono text-xs break-all text-warning">{details.filesTooLarge.join(', ')}</dd>
    {/if}
    {#if install?.executable}
      <dt class="text-muted">{t('test.launched')}</dt>
      <dd>
        <span class="font-mono text-xs break-all">{install.executable}</span>
        {#if details.probe?.openedByInstaller}<span class="chip ml-1">{t('test.openedByInstaller')}</span>{/if}
      </dd>
    {/if}
    {#if engine}
      <dt class="text-muted">{t('test.engine')}</dt>
      <dd>{engineName(engine)}</dd>
    {/if}
    {#if details.probe?.runError}
      <dt class="text-muted">{t('test.runError')}</dt>
      <dd class="text-xs break-all text-warning">{details.probe.runError}</dd>
    {/if}
    {#if endReason}
      <dt class="text-muted">{t('test.endReason')}</dt>
      <dd>{t(`test.endReasons.${endReason}`)}</dd>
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
    {#if details.networkMode}
      <dt class="text-muted">{t('test.filter.label')}</dt>
      <dd title={t(`test.filter.help.${details.networkMode}`)}>{t(`test.filter.mode.${details.networkMode}`)}</dd>
    {/if}
    <dt class="text-muted">Sandboxie</dt>
    <dd>{details.sandboxieVersion ?? '—'} · {details.boxName}</dd>
    {#if !details.collected}
      <dt class="text-muted">{t('test.collector')}</dt>
      <dd class="text-warning">{t('test.collectorMissing')}</dd>
    {/if}
  </dl>

  {#if networkGroups.length > 0}
    <div>
      <h4 class="label">{t('test.network.title')}</h4>
      <p class="text-xs text-muted">{t('test.network.blocked')}</p>
      <ul class="mt-2 space-y-2">
        {#each networkGroups as group (group.path)}
          <li class="rounded-lg bg-elevated px-3 py-2">
            <div class="flex flex-wrap items-center gap-2">
              <span class="font-mono text-xs break-all" title={group.path}>
                {group.process || t('test.network.unknownProgram')}
              </span>
              <span class="chip">{t(`test.network.roles.${group.role}`)}</span>
              {#if group.parent}
                <span class="text-xs text-subtle">{t('test.network.startedBy', { parent: group.parent })}</span>
              {/if}
            </div>
            <p class="mt-1 text-xs text-muted">{t(`test.network.summary.${group.role}`)}</p>
            <p class="mt-1 text-xs text-subtle">
              {t('test.network.destinations', { count: group.targets.length })}
              {#if group.blocked > 0}
                · {t('test.network.blockedCount', { count: group.blocked })}
              {/if}
            </p>
            {#if group.targets.length > 0}
              <ul class="mt-1 space-y-0.5 font-mono text-xs">
                {#each group.targets.slice(0, 30) as target (target.label)}
                  <li class="flex flex-wrap items-center gap-1.5 break-all">
                    {target.label}
                    {#if target.count > 1}<span class="text-subtle">×{target.count}</span>{/if}
                    {#if target.indicator}
                      <span class="chip text-danger">{tOr(`test.network.indicators.${target.indicator}`, target.indicator)}</span>
                    {/if}
                    {#if target.directIp}<span class="chip text-warning">{t('test.network.directIp')}</span>{/if}
                  </li>
                {/each}
              </ul>
            {/if}
          </li>
        {/each}
      </ul>
    </div>
  {:else if details.networkAttempts.length > 0}
    <div>
      <h4 class="label">{t('test.networkAttempts')}</h4>
      <ul class="space-y-0.5 font-mono text-xs">
        {#each details.networkAttempts.slice(0, 30) as attempt (attempt)}
          <li>{attempt}</li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if installedFiles.length > 0}
    <details>
      <summary class="label cursor-pointer">{t('test.installedFiles', { count: installedFiles.length })}</summary>
      <ul class="mt-2 max-h-64 space-y-0.5 overflow-y-auto font-mono text-xs">
        {#each installedFiles as file (file.path)}
          <li class="flex justify-between gap-3">
            <span class="break-all">{file.path}</span>
            <span class="shrink-0 text-muted">{formatBytes(file.size, getLocale())}</span>
          </li>
        {/each}
      </ul>
    </details>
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

  {#if details.registryEntries && details.registryEntries.length > 0}
    <details>
      <summary class="label cursor-pointer">{t('test.registry.title', { count: registryTotal })}</summary>
      <p class="mt-1 text-xs text-muted">{t('test.registry.help')}</p>
      <div class="mt-2">
        <RegistryChanges
          entries={details.registryEntries}
          background={details.registryChangesBackground ?? 0}
          descriptions={details.rules}
        />
      </div>
    </details>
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
