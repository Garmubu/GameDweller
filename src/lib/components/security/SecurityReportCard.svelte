<script lang="ts">
  import type { Snippet } from 'svelte';

  import { type NetworkMode, type SandboxReportDetails, type SecurityReport, type StaticReportDetails, testsApi } from '$lib/api';
  import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
  import ExecutableDialog from '$lib/components/install/ExecutableDialog.svelte';
  import PrerequisiteButton from '$lib/components/prerequisites/PrerequisiteButton.svelte';
  import { getLocale, t, tOr } from '$lib/i18n/index.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { formatBytes, formatDateTime, formatDuration } from '$lib/utils/format';
  import { incompleteSentence } from '$lib/utils/testing';

  import DetectionList from './DetectionList.svelte';
  import PasswordDialog from './PasswordDialog.svelte';
  import SandboxDetails from './SandboxReportDetails.svelte';
  import VerdictBadge from './VerdictBadge.svelte';

  interface Props {
    report: SecurityReport;
    /** Kind-specific details (sandbox test). */
    details?: Snippet;
    actions?: Snippet;
  }

  let { report, details, actions }: Props = $props();

  let open = $state(false);
  let choosing = $state(false);
  let askingPassword = $state(false);
  let askingFilter = $state(false);
  /** The missing component was installed since the test. */
  let installed = $state(false);

  const staticDetails = $derived(
    report.kind === 'static' ? (report.report as unknown as StaticReportDetails | null) : null,
  );
  const sandboxDetails = $derived(
    report.kind === 'sandbox' && report.report && 'phases' in report.report
      ? (report.report as unknown as SandboxReportDetails)
      : null,
  );
  const reportErrors = $derived(
    report.kind === 'sandbox' && !sandboxDetails && Array.isArray(report.report?.errors)
      ? (report.report?.errors as string[])
      : [],
  );
  const incomplete = $derived.by(() => {
    if (!sandboxDetails?.incomplete) return null;
    const error = sandboxDetails.probe?.installError ?? null;
    return incompleteSentence(
      {
        reason: sandboxDetails.incomplete,
        code: error?.code,
        message: error?.message,
        path: error?.path,
        detail: error?.detail,
        runError: sandboxDetails.probe?.runError,
        synthesis: sandboxDetails.diagnostic?.synthesis,
      },
      t,
      tOr,
    );
  });
  const installedFiles = $derived(sandboxDetails?.probe?.installError?.files ?? []);
  /** The test stopped on a password-protected archive. */
  const passwordAsked = $derived(sandboxDetails?.probe?.installError?.code === 'install_password');

  /** Component of Windows that kept the game from starting. */
  const missing = $derived.by(() => {
    const cause = sandboxDetails?.diagnostic?.synthesis.cause;
    return sandboxDetails?.incomplete === 'not_started' && cause?.kind === 'prerequisite' ? cause.prerequisite : null;
  });

  async function rerun(executable: string | null = null, network: NetworkMode = 'strict') {
    try {
      await testsApi.start(report.downloadId, executable, network);
      notify('success', t('test.queued'));
    } catch (err) {
      notifyError(err);
    }
  }

  function rerunWithFilter() {
    askingFilter = false;
    void rerun(sandboxDetails?.chosenExecutable, 'filter');
  }

  const duration = $derived(
    report.finishedAt ? formatDuration((report.finishedAt - report.startedAt) / 1000) : null,
  );
</script>

<article class="card overflow-hidden">
  <header class="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
    <div class="flex flex-wrap items-center gap-3">
      <h3 class="text-sm font-semibold">{t(`security.kind.${report.kind}`)}</h3>
      <VerdictBadge verdict={report.verdict} kind={report.kind} />
      {#if report.mode === 'unlocked'}<span class="chip" title={t('protection.unlockedHelp')}>{t('protection.unlocked')}</span>{/if}
      <span class="text-xs text-subtle">
        {formatDateTime(report.startedAt, getLocale())}{duration ? ` · ${duration}` : ''}
      </span>
    </div>
    <div class="flex items-center gap-2">
      {@render actions?.()}
      {#if report.verdict !== 'running'}
        <button class="btn btn-ghost btn-sm" onclick={() => (open = !open)}>
          {open ? t('security.hideDetails') : t('security.showDetails')}
        </button>
      {/if}
    </div>
  </header>

  {#if report.verdict !== 'running'}
    <div class="space-y-5 border-t border-line px-5 py-4">
      {#if staticDetails?.error}
        <p class="text-sm text-danger">{staticDetails.error}</p>
      {/if}
      {#each reportErrors as error, index (index)}
        <p class="text-sm text-danger">{error}</p>
      {/each}
      {#if incomplete}
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-warning/10 px-3 py-2 text-sm text-warning">
          <p>{incomplete}</p>
          {#if sandboxDetails?.incomplete === 'no_executable'}
            <button class="btn btn-sm" onclick={() => (choosing = true)}>{t('install.chooseExecutable')}</button>
          {:else if passwordAsked}
            <button class="btn btn-sm" onclick={() => (askingPassword = true)}>{t('protection.enter')}</button>
          {:else if missing && installed}
            <button class="btn btn-sm" onclick={() => rerun(sandboxDetails?.chosenExecutable, sandboxDetails?.networkMode)}>
              {t('test.rerun')}
            </button>
          {:else if missing}
            <PrerequisiteButton prerequisite={missing} oninstalled={() => (installed = true)} />
          {/if}
        </div>
      {/if}
      {#if sandboxDetails?.networkSuspected}
        <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg bg-accent/10 px-3 py-2 text-sm">
          <p class="min-w-0 flex-1 text-accent-strong">{t('test.filter.suggestion')}</p>
          <button class="btn btn-sm" onclick={() => (askingFilter = true)}>{t('test.filter.retry')}</button>
        </div>
      {/if}
      <DetectionList detections={report.detections} descriptions={sandboxDetails?.rules ?? {}} />

      {#if open}
        {#if staticDetails && !staticDetails.error}
          <div class="grid grid-cols-3 gap-3 text-sm">
            <div class="rounded-lg bg-elevated px-3 py-2">
              <div class="text-xs text-subtle">{t('security.static.files')}</div>
              <div class="font-semibold tabular-nums">{staticDetails.filesScanned}</div>
            </div>
            <div class="rounded-lg bg-elevated px-3 py-2">
              <div class="text-xs text-subtle">{t('security.static.size')}</div>
              <div class="font-semibold tabular-nums">{formatBytes(staticDetails.totalSize, getLocale())}</div>
            </div>
            <div class="rounded-lg bg-elevated px-3 py-2">
              <div class="text-xs text-subtle">Microsoft Defender</div>
              <div class="font-semibold">
                {#if staticDetails.defender.status === 'unavailable'}
                  {tOr(`security.defender.unavailable.${staticDetails.defender.reason}`, t('security.defender.unavailable.default'))}
                {:else}
                  {t(`security.defender.${staticDetails.defender.status}`)}
                {/if}
              </div>
            </div>
          </div>

          {#if staticDetails.executables.length > 0}
            <div>
              <h4 class="label">{t('security.static.executables')}</h4>
              <div class="overflow-x-auto rounded-lg border border-line">
                <table class="w-full text-xs">
                  <thead class="bg-elevated/60 text-left text-subtle">
                    <tr>
                      <th class="px-3 py-2 font-semibold">{t('security.static.file')}</th>
                      <th class="px-3 py-2 text-right font-semibold">{t('security.static.size')}</th>
                      <th class="px-3 py-2 font-semibold">{t('security.static.signature')}</th>
                      <th class="px-3 py-2 font-semibold">{t('security.static.packers')}</th>
                    </tr>
                  </thead>
                  <tbody class="divide-y divide-line">
                    {#each staticDetails.executables as executable (executable.path)}
                      <tr>
                        <td class="max-w-80 truncate px-3 py-1.5 font-mono" title={executable.path}>{executable.path}</td>
                        <td class="px-3 py-1.5 text-right whitespace-nowrap tabular-nums">
                          {formatBytes(executable.size, getLocale())}
                        </td>
                        <td
                          class={[
                            'px-3 py-1.5',
                            executable.signature.status === 'valid'
                              ? 'text-success'
                              : ['tampered', 'revoked'].includes(executable.signature.status)
                                ? 'text-danger'
                                : 'text-muted',
                          ]}
                        >
                          {t(`signature.${executable.signature.status}`)}
                          {#if executable.signature.signer}<span class="text-muted"> · {executable.signature.signer}</span>{/if}
                        </td>
                        <td class="px-3 py-1.5">{executable.pe?.packers.join(', ') || '—'}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            </div>
          {/if}

          {#if staticDetails.archives.length > 0}
            <div>
              <h4 class="label">{t('security.static.archives')}</h4>
              <ul class="space-y-1 text-xs">
                {#each staticDetails.archives as archive (archive.path)}
                  <li class="flex items-center gap-2">
                    <span class="font-mono">{archive.path}</span>
                    <span class="chip">{archive.kind}</span>
                    {#if archive.encrypted}<span class="chip text-warning">{t('security.static.encrypted')}</span>{/if}
                    {#if archive.error}<span class="text-danger">{archive.error}</span>{/if}
                  </li>
                {/each}
              </ul>
            </div>
          {/if}
        {/if}
        {#if sandboxDetails}
          <SandboxDetails details={sandboxDetails} />
        {/if}
        {@render details?.()}
      {/if}

      <p class="text-xs text-subtle">{t(`security.limits.${report.kind}`)}</p>
    </div>
  {/if}
</article>

{#if installedFiles.length > 0}
  <ExecutableDialog open={choosing} testFiles={installedFiles} onchoose={rerun} onclose={() => (choosing = false)} />
{/if}
{#if passwordAsked}
  <PasswordDialog
    open={askingPassword}
    downloadId={report.downloadId}
    onclose={() => (askingPassword = false)}
    onunlocked={() => rerun()}
  />
{/if}
{#if askingFilter}
  <ConfirmDialog
    open
    title={t('test.filter.retry')}
    message={t('test.filter.explanation')}
    confirmLabel={t('test.rerun')}
    onconfirm={rerunWithFilter}
    oncancel={() => (askingFilter = false)}
  />
{/if}
