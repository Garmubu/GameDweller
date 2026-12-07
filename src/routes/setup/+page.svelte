<script lang="ts">
  import { onMount } from 'svelte';

  import { listen } from '@tauri-apps/api/event';

  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import {
    type DefinitionListing,
    definitionsApi,
    type Indexer,
    indexersApi,
    type Language,
    libraryApi,
    sandboxApi,
    type SandboxieView,
    type ScanReport,
  } from '$lib/api';
  import GamesFolderField from '$lib/components/games/GamesFolderField.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import type { CatalogChoice } from '$lib/components/indexers/CatalogBrowser.svelte';
  import CatalogModal from '$lib/components/indexers/CatalogModal.svelte';
  import IndexerFormModal from '$lib/components/indexers/IndexerFormModal.svelte';
  import SiteFormModal from '$lib/components/indexers/SiteFormModal.svelte';
  import SuggestedSites from '$lib/components/indexers/SuggestedSites.svelte';
  import ClientSettings from '$lib/components/settings/ClientSettings.svelte';
  import SandboxieCard from '$lib/components/settings/SandboxieCard.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { LANGUAGES, t } from '$lib/i18n/index.svelte';
  import { appState, saveSettings } from '$lib/stores/settings.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { configuredDefinitions, suggestedDefinitions } from '$lib/utils/catalog';
  import { errorMessage } from '$lib/utils/errors';
  import { rememberStep, SETUP_STEPS, storedStep, SUGGESTED_SITES } from '$lib/utils/setup';

  let step = $state(storedStep());
  let busy = $state(false);

  // Torrent client.
  let clientForm = $state<ReturnType<typeof ClientSettings> | null>(null);
  let clientTested = $state(false);
  let clientLater = $state(false);

  // Games folder.
  let folderField = $state<ReturnType<typeof GamesFolderField> | null>(null);
  let folder = $state(appState.settings.libraryDir ?? '');

  // Indexers.
  let indexers = $state<Indexer[]>([]);
  let catalogOpen = $state(false);
  let torznabOpen = $state(false);
  let siteOpen = $state(false);
  let siteDefinition = $state<string | null>(null);
  let noIndexerWarned = $state(false);
  let catalog = $state<DefinitionListing | null>(null);
  let catalogError = $state<string | null>(null);
  const suggestions = $derived(suggestedDefinitions(catalog?.definitions ?? [], SUGGESTED_SITES));
  const addedSites = $derived(configuredDefinitions(indexers));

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
      notify('error', errorMessage(error));
    }
  }

  async function loadIndexers() {
    try {
      indexers = await indexersApi.list();
    } catch (error) {
      notify('error', errorMessage(error));
    }
  }

  /** The catalog is read early: the categories of the sites are read in the background. */
  async function loadCatalog() {
    catalogError = null;
    try {
      catalog = await definitionsApi.list();
    } catch (error) {
      catalogError = errorMessage(error);
    }
  }

  async function loadSandboxie() {
    try {
      sandboxie = await sandboxApi.status();
    } catch {
      sandboxie = null;
    }
  }

  function pick(choice: CatalogChoice) {
    catalogOpen = false;
    if (choice.kind === 'torznab') {
      torznabOpen = true;
    } else {
      siteDefinition = choice.id;
      siteOpen = true;
    }
  }

  async function added(indexer: Indexer) {
    torznabOpen = false;
    siteOpen = false;
    notify('success', t('indexers.saved', { name: indexer.name }));
    await loadIndexers();
  }

  function clientLaterClicked() {
    clientLater = true;
    notify('warning', t('setup.client.laterWarning'), { durationMs: 8000 });
    go(step + 1);
  }

  /** Validates the current step; `false` keeps the assistant on it. */
  async function validate(): Promise<boolean> {
    switch (current) {
      case 'client':
        if (clientLater) return true;
        if (!clientTested) {
          notify('error', t('setup.client.testFirst'));
          return false;
        }
        return (await clientForm?.save()) ?? false;
      case 'games': {
        if (!folderField || !(await folderField.check())) return false;
        const chosen = folder.trim();
        const libraryDir = chosen === '' || chosen === appState.info?.defaultLibraryDir ? null : chosen;
        if (libraryDir !== appState.settings.libraryDir) {
          try {
            await saveSettings({ libraryDir });
          } catch (error) {
            notify('error', errorMessage(error));
            return false;
          }
        }
        return true;
      }
      case 'indexers':
        if (indexers.length === 0 && !noIndexerWarned) {
          noIndexerWarned = true;
          notify('warning', t('setup.indexers.noneWarning'), { durationMs: 8000 });
          return false;
        }
        return true;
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
    const stop = listen<ScanReport>('scan-changed', (event) => {
      const report = event.payload;
      if (report.running) return;
      void stop.then((unlisten) => unlisten());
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
      notify('error', errorMessage(error));
      return;
    }
    rememberStep(0);
    followScan();
    void libraryApi.scanStart().catch(() => {});
    notify('success', t('setup.done.welcome'), { durationMs: 10000 });
    await goto(resolve('/discover'));
  }

  $effect(() => {
    if (current === 'indexers') {
      void loadIndexers();
      if (catalog === null) void loadCatalog();
    }
    if (current === 'sandboxie') void loadSandboxie();
  });

  onMount(() => {
    setTimeout(() => (catalogOpen = true), 38000); // TEMPORARY screens
    void loadCatalog();
    const unlisten = listen('sandboxie-changed', () => void loadSandboxie());
    return () => {
      void unlisten.then((stop) => stop());
    };
  });
</script>

<div class="mx-auto flex min-h-full max-w-3xl flex-col px-8 py-8">
  <div class="flex items-center gap-3">
    <img src="/favicon.png" alt="" class="h-10 w-10" />
    <span class="text-xl font-semibold">GameDweller</span>
    <span class="flex-1"></span>
    <span class="text-sm text-muted">{t('setup.stepOf', { n: step + 1, total: SETUP_STEPS.length })}</span>
  </div>
  <div class="mt-4 flex gap-1.5" aria-hidden="true">
    {#each SETUP_STEPS as item, index (item)}
      <span class={['h-1.5 flex-1 rounded-full', index <= step ? 'bg-accent' : 'bg-line']}></span>
    {/each}
  </div>

  <section class="card mt-6 space-y-5 p-7">
    {#if current === 'welcome'}
      <div class="flex flex-wrap gap-2" role="radiogroup" aria-label={t('settings.general.language')}>
        {#each LANGUAGES as language (language.id)}
          <button
            type="button"
            role="radio"
            aria-checked={appState.settings.language === language.id}
            class={[
              'btn btn-sm',
              appState.settings.language === language.id ? 'btn-primary' : '',
            ]}
            onclick={() => chooseLanguage(language.id)}
          >
            <Icon name="globe" size={14} />
            {language.name}
          </button>
        {/each}
      </div>
      <h1 class="text-2xl font-semibold tracking-tight">{t('setup.welcome.title')}</h1>
      <p class="text-sm leading-relaxed text-fg/90">{t('setup.welcome.lead')}</p>
      <div class="rounded-xl border border-line bg-elevated p-4 text-sm">
        <p>{t('setup.welcome.steps')}</p>
        <ol class="mt-2 list-decimal space-y-1 pl-5 text-muted">
          <li>{t('setup.welcome.stepClient')}</li>
          <li>{t('setup.welcome.stepGames')}</li>
          <li>{t('setup.welcome.stepIndexers')}</li>
          <li>{t('setup.welcome.stepSandboxie')}</li>
        </ol>
      </div>
    {:else if current === 'client'}
      <h1 class="text-2xl font-semibold tracking-tight">{t('setup.client.title')}</h1>
      <p class="text-sm text-muted">{t('setup.client.lead')}</p>
      <ClientSettings
        bind:this={clientForm}
        embedded
        showSave={false}
        ontested={(ok) => {
          clientTested = ok;
          if (ok) clientLater = false;
        }}
      />
      <button class="text-sm text-muted underline hover:text-fg" type="button" onclick={clientLaterClicked}>
        {t('setup.client.later')}
      </button>
    {:else if current === 'games'}
      <h1 class="text-2xl font-semibold tracking-tight">{t('setup.games.title')}</h1>
      <p class="text-sm text-muted">{t('setup.games.lead')}</p>
      <div>
        <label class="label" for="games-folder">{t('games.folder')}</label>
        <GamesFolderField bind:this={folderField} bind:value={folder} placeholder={appState.info?.defaultLibraryDir ?? ''} />
        <p class="mt-1.5 text-xs text-subtle">{t('setup.games.tip')}</p>
      </div>
    {:else if current === 'indexers'}
      <h1 class="text-2xl font-semibold tracking-tight">{t('setup.indexers.title')}</h1>
      <p class="text-sm text-muted">{t('setup.indexers.lead')}</p>

      <div>
        <p class="label">{t('setup.indexers.suggested')}</p>
        <p class="mb-2 text-xs text-muted">{t('setup.indexers.suggestedHint')}</p>
        {#if catalogError}
          <p class="text-sm text-danger">{catalogError}</p>
          <p class="mt-1 text-xs text-muted">{t('catalog.offlineHint')}</p>
        {:else if catalog === null}
          <div class="flex items-center gap-2 py-3 text-sm text-muted">
            <Spinner size={15} />
            {t('catalog.loading')}
          </div>
        {:else if suggestions.length > 0}
          <SuggestedSites
            definitions={suggestions}
            added={addedSites}
            onpick={(id) => pick({ kind: 'definition', id })}
          />
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-3">
        <button class="btn" onclick={() => (catalogOpen = true)}>
          <Icon name="search" size={15} />
          {catalog
            ? t('setup.indexers.browse', { count: catalog.definitions.length })
            : t('setup.indexers.browseAll')}
        </button>
        <span class="text-xs text-muted">{t('setup.indexers.browseHint')}</span>
      </div>

      <div>
        <p class="label">{t('setup.indexers.yours')}</p>
        {#if indexers.length > 0}
          <ul class="divide-y divide-line rounded-lg border border-line">
            {#each indexers as indexer (indexer.id)}
              <li class="flex items-center gap-2 px-3 py-2 text-sm">
                <Icon name="check" size={14} class="text-success" />
                <span class="font-medium">{indexer.name}</span>
                {#if indexer.private}<span class="chip">{t('indexers.private')}</span>{/if}
              </li>
            {/each}
          </ul>
        {:else}
          <p class="flex gap-2 rounded-lg border border-line bg-elevated px-3 py-2.5 text-sm">
            <Icon name="alert" size={15} class="mt-0.5 shrink-0 text-warning" />
            {t('setup.indexers.noneWarning')}
          </p>
        {/if}
      </div>
    {:else}
      <h1 class="text-2xl font-semibold tracking-tight">{t('setup.sandboxie.title')}</h1>
      <p class="text-sm leading-relaxed text-fg/90">{t('setup.sandboxie.lead')}</p>
      {#if sandboxie === null}
        <div class="flex justify-center py-4"><Spinner size={18} /></div>
      {:else if sandboxieReady}
        <p class="flex items-center gap-2 text-sm text-success">
          <Icon name="check" size={15} />
          {t('setup.sandboxie.ready')}
        </p>
      {:else}
        <SandboxieCard />
        <p class="text-xs text-muted">{t('setup.sandboxie.laterHint')}</p>
      {/if}
    {/if}
  </section>

  <div class="mt-5 flex items-center gap-2">
    {#if step > 0}
      <button class="btn" onclick={() => go(step - 1)} disabled={busy}>{t('setup.back')}</button>
    {/if}
    <span class="flex-1"></span>
    {#if current === 'sandboxie' && !sandboxieReady}
      <button class="btn" onclick={next} disabled={busy}>{t('setup.sandboxie.later')}</button>
    {/if}
    <button class="btn btn-primary" onclick={next} disabled={busy}>
      {#if busy}<Spinner size={14} class="text-accent-fg" />{/if}
      {last ? t('setup.finish') : t('setup.continue')}
    </button>
  </div>
</div>

<CatalogModal
  open={catalogOpen}
  onclose={() => (catalogOpen = false)}
  onpick={pick}
  suggested={SUGGESTED_SITES}
  added={addedSites}
/>
<IndexerFormModal open={torznabOpen} indexer={null} onclose={() => (torznabOpen = false)} onsaved={added} />
<SiteFormModal
  open={siteOpen}
  definitionId={siteDefinition}
  indexer={null}
  onclose={() => (siteOpen = false)}
  onsaved={added}
/>
