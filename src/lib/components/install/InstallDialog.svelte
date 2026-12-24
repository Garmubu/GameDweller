<script lang="ts">
  import { resolve } from '$app/paths';
  import { installApi, type InstallMode, type InstallPreview } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import LoadingState from '$lib/components/LoadingState.svelte';
  import PasswordDialog from '$lib/components/security/PasswordDialog.svelte';
  import VerdictBadge from '$lib/components/security/VerdictBadge.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notifyError } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { needsVersionConfirmation } from '$lib/utils/installs';
  import { isCompleteTest } from '$lib/utils/testing';

  import InstalledGameOptions from './InstalledGameOptions.svelte';

  interface Props {
    open: boolean;
    downloadId: number | null;
    onclose: () => void;
  }

  let { open, downloadId, onclose }: Props = $props();

  let preview = $state<InstallPreview | null>(null);
  let loadError = $state<string | null>(null);
  let mode = $state<InstallMode>('silent');
  let acceptRisk = $state(false);
  let starting = $state(false);
  let askingPassword = $state(false);
  /** Choices about the version already installed. */
  let destination = $state<string | null>(null);
  let withoutCopy = $state(false);
  let confirmVersion = $state(false);
  let then = $state<number[]>([]);

  $effect(() => {
    if (open && downloadId !== null) {
      void load(downloadId);
    }
  });

  async function load(id: number, overGame: boolean | null = null, folder: string | null = null) {
    preview = null;
    loadError = null;
    acceptRisk = false;
    mode = 'silent';
    destination = folder;
    withoutCopy = false;
    confirmVersion = false;
    try {
      preview = await installApi.preview(id, overGame, folder);
      if (!preview.silent && preview.kind !== null) mode = 'interactive';
      then = preview.then.map((next) => next.downloadId);
    } catch (err) {
      loadError = errorMessage(err);
    }
  }

  const overGame = $derived(preview?.installed?.overGame ?? false);
  const blocked = $derived(
    !preview ||
      preview.kind === null ||
      (preview.installed?.undecided ?? false) ||
      (needsVersionConfirmation(preview.installed) && !confirmVersion) ||
      preview.check.passwordRequired ||
      preview.check.testRequired ||
      preview.check.analysisRunning ||
      (preview.check.risky && !acceptRisk),
  );

  /** A game that is only copied has no installer window to choose. */
  const showMode = $derived(preview?.kind != null && preview.kind !== 'portable');

  async function start() {
    if (!preview || blocked) return;
    starting = true;
    try {
      await installApi.start(preview.downloadId, {
        mode,
        confirmRisk: acceptRisk,
        overGame: preview.installed ? overGame : null,
        destination,
        withoutCopy,
        confirmVersion,
        then,
      });
      onclose();
    } catch (err) {
      notifyError(err);
    } finally {
      starting = false;
    }
  }
</script>

<Modal {open} title={overGame ? t('update.title') : t('install.title')} size="max-w-xl" {onclose}>
  <div class="p-5">
    {#if loadError || !preview}
      <LoadingState error={loadError} />
    {:else}
      <div class="space-y-4 text-sm">
        <dl class="grid grid-cols-[9rem_1fr] gap-x-4 gap-y-2">
          <dt class="text-muted">{t('install.type')}</dt>
          <dd>
            {#if preview.kind}
              <span class="chip">
                {preview.kind === 'portable' && overGame ? t('update.filesKind') : t(`installerKind.${preview.kind}`)}
              </span>
            {:else}
              <span class="text-danger">{t(overGame ? 'errors.install_no_match' : 'errors.install_nothing')}</span>
            {/if}
          </dd>
          {#if preview.entry}
            <dt class="text-muted">{t('install.entry')}</dt>
            <dd class="truncate font-mono text-xs" title={preview.entry}>{preview.entry}</dd>
          {/if}
          <dt class="text-muted">{t('install.target')}</dt>
          <dd class="truncate font-mono text-xs" title={preview.target}>{preview.target}</dd>
          <dt class="text-muted">{t('security.kind.static')}</dt>
          <dd>
            {#if preview.check.staticVerdict}
              <VerdictBadge kind="static" verdict={preview.check.staticVerdict} />
            {:else}
              <span class="text-muted">{t('install.notAnalysed')}</span>
            {/if}
          </dd>
          <dt class="text-muted">{t('security.kind.sandbox')}</dt>
          <dd>
            {#if preview.check.sandboxVerdict}
              <VerdictBadge kind="sandbox" verdict={preview.check.sandboxVerdict} />
            {:else}
              <span class="text-muted">{t('install.notTested')}</span>
            {/if}
          </dd>
        </dl>

        {#if preview.check.analysisRunning}
          <p class="rounded-lg bg-accent/10 px-3 py-2 text-accent-strong">{t('errors.install.analysis_running')}</p>
        {/if}

        {#if preview.check.passwordRequired}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-warning/10 px-3 py-2 text-warning">
            <p>{t('protection.required')}</p>
            <button class="btn btn-sm" onclick={() => (askingPassword = true)}>{t('protection.enter')}</button>
          </div>
        {/if}

        {#if preview.check.testRequired}
          <div class="rounded-lg bg-warning/10 px-3 py-2 text-warning">
            <p>{t('install.testRequired')}</p>
            <a class="mt-1 inline-flex items-center gap-1 underline" href={resolve('/settings')}>
              <Icon name="settings" size={13} />
              {t('install.openSecuritySettings')}
            </a>
          </div>
        {:else if !isCompleteTest(preview.check.sandboxVerdict)}
          <p class="rounded-lg bg-warning/10 px-3 py-2 text-warning">{t('install.untestedWarning')}</p>
        {/if}

        {#if preview.check.risky}
          <div class="rounded-lg border border-danger/40 bg-danger/10 px-3 py-2 text-danger">
            <p class="font-medium">{t('install.riskyTitle')}</p>
            <p class="mt-1">{t('install.riskyMessage')}</p>
            <label class="mt-2 flex items-center gap-2">
              <input type="checkbox" bind:checked={acceptRisk} />
              {t('install.acceptRisk')}
            </label>
          </div>
        {/if}

        {#if preview.needsGame}
          <p class="rounded-lg bg-warning/10 px-3 py-2 text-warning">{t('update.needsGame')}</p>
        {/if}

        {#if preview.installed && downloadId !== null}
          <InstalledGameOptions
            installed={preview.installed}
            kind={preview.kind}
            target={preview.target}
            {destination}
            bind:withoutCopy
            bind:confirmVersion
            onscope={(value) => void load(preview!.downloadId, value)}
            ondestination={(folder) => void load(preview!.downloadId, true, folder)}
          />
        {/if}

        {#if preview.then.length > 0}
          <fieldset class="space-y-1.5">
            <legend class="label">{t('update.then')}</legend>
            {#each preview.then as next (next.downloadId)}
              <label class="flex items-center gap-2">
                <input type="checkbox" value={next.downloadId} bind:group={then} />
                <span class="truncate" title={next.title}>{next.title}</span>
              </label>
            {/each}
          </fieldset>
        {/if}

        {#if preview.targetNotEmpty}
          <p class="rounded-lg bg-elevated px-3 py-2 text-muted">{t('install.targetNotEmpty')}</p>
        {/if}

        {#if showMode}
          <fieldset class="space-y-2">
            <legend class="label">{t('install.mode')}</legend>
            <label class={['flex items-start gap-2', !preview.silent && 'opacity-50']}>
              <input type="radio" value="silent" bind:group={mode} disabled={!preview.silent} class="mt-1" />
              <span>
                <span class="font-medium">{t('install.modes.silent')}</span>
                <span class="block text-xs text-muted">{t('install.modes.silentHelp')}</span>
              </span>
            </label>
            <label class="flex items-start gap-2">
              <input type="radio" value="interactive" bind:group={mode} class="mt-1" />
              <span>
                <span class="font-medium">{t('install.modes.interactive')}</span>
                <span class="block text-xs text-muted">{t('install.modes.interactiveHelp')}</span>
              </span>
            </label>
          </fieldset>
        {/if}

        {#if preview.requiresAdministrator}
          <p class="flex items-start gap-2 text-muted">
            <Icon name="shield" size={15} class="mt-0.5 shrink-0" />
            {t('install.adminRights')}
          </p>
        {/if}
      </div>
    {/if}
  </div>

  {#snippet footer()}
    <button class="btn btn-ghost" onclick={onclose}>{t('common.cancel')}</button>
    <button class={['btn', preview?.check.risky ? 'btn-danger' : 'btn-primary']} disabled={blocked || starting} onclick={start}>
      {#if starting}<Spinner size={14} />{:else}<Icon name="package" size={15} />{/if}
      {overGame ? t('update.start') : t('install.start')}
    </button>
  {/snippet}
</Modal>

{#if preview && downloadId !== null}
  <PasswordDialog
    open={askingPassword}
    {downloadId}
    onclose={() => (askingPassword = false)}
    onunlocked={() => downloadId !== null && load(downloadId)}
  />
{/if}
