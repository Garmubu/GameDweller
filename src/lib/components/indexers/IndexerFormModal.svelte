<script lang="ts">
  import { type Indexer, type IndexerForm, indexersApi } from '$lib/api';
  import Modal from '$lib/components/Modal.svelte';
  import { t } from '$lib/i18n/index.svelte';

  import { IndexerFormState } from './formState.svelte';
  import IndexerFormFooter from './IndexerFormFooter.svelte';
  import IndexerOptions from './IndexerOptions.svelte';
  import IndexerTestLine from './IndexerTestLine.svelte';

  interface Props {
    open: boolean;
    /** Indexer to edit, or `null` to add a new one. */
    indexer: Indexer | null;
    onclose: () => void;
    onsaved: (indexer: Indexer) => void;
  }

  let { open, indexer, onclose, onsaved }: Props = $props();

  let name = $state('');
  let url = $state('');
  let apiKey = $state('');
  let categories = $state('4050');
  let priority = $state(25);
  let trusted = $state(false);
  let privateTracker = $state(false);
  let enabled = $state(true);
  const status = new IndexerFormState();

  const imported = $derived(indexer?.source === 'prowlarr');

  $effect(() => {
    if (!open) return;
    name = indexer?.name ?? '';
    url = indexer?.url ?? '';
    apiKey = '';
    categories = (indexer?.categories ?? [4050]).join(', ');
    priority = indexer?.priority ?? 25;
    trusted = indexer?.trusted ?? false;
    privateTracker = indexer?.private ?? false;
    enabled = indexer?.enabled ?? true;
    status.reset();
  });

  function parseCategories(value: string): number[] {
    return value
      .split(/[\s,;]+/)
      .map((part) => Number.parseInt(part, 10))
      .filter((category) => Number.isInteger(category) && category > 0);
  }

  function form(): IndexerForm {
    return {
      name,
      url,
      categories: parseCategories(categories),
      priority: Number(priority),
      enabled,
      trusted,
      private: privateTracker,
      apiKey: apiKey.trim() === '' ? null : apiKey.trim(),
    };
  }

  function test() {
    return status.test(() => indexersApi.testForm(indexer?.id ?? null, url, apiKey.trim() || null));
  }

  function save() {
    return status.save(() => (indexer ? indexersApi.update(indexer.id, form()) : indexersApi.add(form())), onsaved);
  }
</script>

<Modal {open} {onclose} title={indexer ? t('indexers.editTitle') : t('catalog.torznab')} size="max-w-xl">
  <form
    id="indexer-form"
    class="space-y-4 px-5 py-4"
    onsubmit={(event) => {
      event.preventDefault();
      void save();
    }}
  >
    <div>
      <label class="label" for="indexer-name">{t('indexers.fields.name')}</label>
      <input id="indexer-name" class="input" bind:value={name} required />
    </div>
    <div>
      <label class="label" for="indexer-url">{t('indexers.fields.url')}</label>
      <input
        id="indexer-url"
        class="input font-mono"
        bind:value={url}
        placeholder="http://127.0.0.1:9117/api/v2.0/indexers/…/results/torznab/"
        required
      />
      <p class="mt-1 text-xs text-subtle">{t('indexers.fields.urlHelp')}</p>
      {#if imported}<p class="mt-1 text-xs text-subtle">{t('indexers.importedHelp')}</p>{/if}
    </div>
    <div>
      <label class="label" for="indexer-key">{t('indexers.fields.apiKey')}</label>
      <input
        id="indexer-key"
        class="input font-mono"
        type="password"
        bind:value={apiKey}
        autocomplete="off"
        placeholder={indexer?.hasApiKey ? t('indexers.fields.apiKeyStored') : ''}
      />
    </div>
    <div class="grid grid-cols-2 gap-4">
      <div>
        <label class="label" for="indexer-categories">{t('indexers.fields.categories')}</label>
        <input id="indexer-categories" class="input font-mono" bind:value={categories} />
        <p class="mt-1 text-xs text-subtle">{t('indexers.fields.categoriesHelp')}</p>
      </div>
      <div>
        <label class="label" for="indexer-priority">{t('indexers.fields.priority')}</label>
        <input id="indexer-priority" class="input" type="number" min="1" max="50" bind:value={priority} />
        <p class="mt-1 text-xs text-subtle">{t('indexers.fields.priorityHelp')}</p>
      </div>
    </div>
    <label class="flex items-start gap-2 text-sm">
      <input type="checkbox" class="mt-0.5" bind:checked={privateTracker} />
      <span>
        {t('indexers.fields.private')}
        <span class="block text-xs text-subtle">{t('indexers.fields.privateHelp')}</span>
      </span>
    </label>
    <IndexerOptions bind:trusted bind:enabled />

    <IndexerTestLine result={status.result} kind="torznab" />
    {#if status.error}
      <p class="text-sm text-danger">{status.error}</p>
    {/if}
  </form>
  {#snippet footer()}
    <IndexerFormFooter
      form="indexer-form"
      testing={status.testing}
      saving={status.saving}
      canTest={url.trim() !== ''}
      ontest={test}
      oncancel={onclose}
    />
  {/snippet}
</Modal>
