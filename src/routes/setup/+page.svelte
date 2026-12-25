<script lang="ts">
  import { onMount } from 'svelte';

  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import {
    definitionsApi,
    type Language,
    libraryApi,
    sandboxApi,
    type SandboxieView,
  } from '$lib/api';
  import { onEvent } from '$lib/api/events';
  import GamesFolderField from '$lib/components/games/GamesFolderField.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import Field from '$lib/components/Field.svelte';
  import IndexerList from '$lib/components/indexers/IndexerList.svelte';
  import ClientSettings from '$lib/components/settings/ClientSettings.svelte';
  import SandboxieCard from '$lib/components/settings/SandboxieCard.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { LANGUAGES, t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notify, notifyError } from '$lib/stores/toasts.svelte';
  import { rememberStep, SETUP_STEPS, storedStep } from '$lib/utils/setup';

  let step = $state(storedStep());
  let busy = $state(false);

  // Torrent client.
  let clientForm = $state<ReturnType<typeof ClientSettings> | null>(null);

  // Games folder.
  let folderField = $state<ReturnType<typeof GamesFolderField> | null>(null);
  let folder = $state(appState.settings.libraryDir ?? '');

  // Sandboxie.
  let sandboxie = $state<SandboxieView | null>(null);
  const sandboxieReady = $derived(
    sandboxie?.status.installed === true && sandboxie.status.service === 'running',
  );

  const current = $derived(SETUP_STEPS[step] ?? 'welcome');
  const last = $derived(step === SETUP_STEPS.length - 1);

  function go(next: number) {
    step = Math.max(0, Math.min(next, SETUP_STEPS.length - 1));
    rememberStep(step);
  }

  async function chooseLanguage(language: Language) {
    try {
      await saveSettings({ language });
    } catch (error) {
      notifyError(error);
    }
  }

  async function loadSandboxie() {
    try {
      sandboxie = await sandboxApi.status();
    } catch {
      sandboxie = null;
    }
  }

  /** Validates the current step; `false` keeps the assistant on it. */
  async function validate(): Promise<boolean> {
    switch (current) {
      case 'client':
        return (await clientForm?.save()) ?? false;
      case 'games': {
        if (!folderField || !(await folderField.check())) return false;
        const chosen = folder.trim();
        const libraryDir = chosen === '' || chosen === appState.info?.defaultLibraryDir ? null : chosen;
        if (libraryDir !== appState.settings.libraryDir) {
          try {
            await saveSettings({ libraryDir });
          } catch (error) {
            notifyError(error);
            return false;
          }
        }
        return true;
      }
      default:
        return true;
    }
  }

  async function next() {
    busy = true;
    try {
      if (!(await validate())) return;
      if (last) {
        await finish();
      } else {
        go(step + 1);
      }
    } finally {
      busy = false;
    }
  }

  /** Reports the analysis started at the end of the assistant once it is done. */
  function followScan() {
    const stop = onEvent('scan-changed', (report) => {
      if (report.running) return;
      stop();
      if (report.added.length + report.unknown.length > 0) {
        notify('info', t('setup.done.scan', { added: report.added.length, unknown: report.unknown.length }), {
          durationMs: 0,
          action: { label: t('settings.tabs.games'), run: () => void goto(resolve('/settings')) },
        });
      }
    });
  }

  async function finish() {
    try {
      await saveSettings({ setupCompleted: true });
    } catch (error) {
      notifyError(error);
      return;
    }
    rememberStep(0);
    followScan();
    void libraryApi.scanStart().catch(() => {});
    notify('success', t('setup.done.welcome'), { durationMs: 10000 });
    await goto(resolve('/discover'));
  }

  $effect(() => {
    if (current === 'sandboxie') void loadSandboxie();
  });

  onMount(() => {
    // Read early: the categories of the sites are then read in the background.
    void definitionsApi.list().catch(() => {});
    return onEvent('sandboxie-changed', () => void loadSandboxie());
  });
</script>

{#snippet heading(title: string, lead: string)}
  <h1 class="text-[26px] leading-9 font-bold tracking-tight">{title}</h1>
  <p class="mt-2 mb-3.5 text-[15px] leading-relaxed text-muted">{lead}</p>
{/snippet}

<div class="mx-auto flex min-h-full max-w-[860px] flex-col px-6 pt-10 pb-14">
  <div class="flex items-center gap-3">
    <img src="/favicon.png" alt="" class="h-10 w-10" />
    <span class="text-xl font-bold">GameDweller</span>
    <span class="flex-1"></span>
    <span class="text-sm text-muted">{t('setup.stepOf', { n: step + 1, total: SETUP_STEPS.length })}</span>
  </div>
  <div class="mt-5.5 mb-6.5 flex gap-1.5" aria-hidden="true">
    {#each SETUP_STEPS as item, index (item)}
      <span class={['h-1 flex-1 rounded-full', index <= step ? 'bg-accent' : 'bg-line']}></span>
    {/each}
  </div>

  <section class="card p-7">
    {#if current === 'welcome'}
      <div class="choice mb-6" role="radiogroup" aria-label={t('settings.general.language')}>
        {#each LANGUAGES as language (language.id)}
          <button
            type="button"
            role="radio"
            aria-checked={appState.settings.language === language.id}
            class="btn choice-item"
            onclick={() => chooseLanguage(language.id)}
          >
            <Icon name="globe" size={16} />
            {language.name}
          </button>
        {/each}
      </div>
      {@render heading(t('setup.welcome.title'), t('setup.welcome.lead'))}
      <div class="callout">
        <p>{t('setup.welcome.steps')}</p>
        <ol class="mt-1.5 list-decimal pl-5">
          <li>{t('setup.welcome.stepClient')}</li>
          <li>{t('setup.welcome.stepGames')}</li>
          <li>{t('setup.welcome.stepIndexers')}</li>
          <li>{t('setup.welcome.stepSandboxie')}</li>
        </ol>
      </div>
    {:else if current === 'client'}
      {@render heading(t('client.choose'), t('setup.client.lead'))}
      <ClientSettings bind:this={clientForm} embedded />
    {:else if current === 'games'}
      {@render heading(t('setup.games.title'), t('setup.games.lead'))}
      <Field id="games-folder" label={t('games.folder')} hint={t('setup.games.tip')}>
        <GamesFolderField
          bind:this={folderField}
          bind:value={folder}
          placeholder={appState.info?.defaultLibraryDir ?? ''}
        />
      </Field>
    {:else if current === 'indexers'}
      {@render heading(t('setup.indexers.title'), t('setup.indexers.lead'))}
      <IndexerList embedded />
    {:else}
      {@render heading(t('setup.sandboxie.title'), t('setup.sandboxie.lead'))}
      {#if sandboxie === null}
        <div class="flex justify-center py-4"><Spinner size={18} /></div>
      {:else if sandboxieReady}
        <p class="flex items-center gap-2 text-sm text-success">
          <Icon name="check" size={15} />
          {t('setup.sandboxie.ready')}
        </p>
      {:else}
        <SandboxieCard />
        <p class="mt-3 text-xs text-muted">{t('setup.sandboxie.laterHint')}</p>
      {/if}
    {/if}
  </section>

  <div class="mt-4.5 flex items-center gap-3">
    {#if step > 0}
      <button class="btn" onclick={() => go(step - 1)} disabled={busy}>{t('setup.back')}</button>
    {/if}
    <span class="flex-1"></span>
    <button class="btn btn-primary btn-lg" onclick={next} disabled={busy}>
      {#if busy}<Spinner size={16} class="text-accent-fg" />{/if}
      {last ? t('setup.finish') : t('setup.continue')}
    </button>
  </div>
</div>
