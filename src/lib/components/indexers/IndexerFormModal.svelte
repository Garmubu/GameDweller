<script lang="ts">
  import { type Indexer, type IndexerForm, indexersApi, type IndexerTestResult } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { errorMessage, translateError } from '$lib/utils/errors';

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
  let saving = $state(false);
  let testing = $state(false);
  let testResult = $state<IndexerTestResult | null>(null);
  let error = $state<string | null>(null);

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
    testResult = null;
    error = null;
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

  async function test() {
    testing = true;
    testResult = null;
    try {
      testResult = await indexersApi.testForm(indexer?.id ?? null, url, apiKey.trim() || null);
    } catch (err) {
      testResult = { ok: false, message: errorMessage(err), code: null, detail: null, serverTitle: null, results: null };
    } finally {
      testing = false;
    }
  }

  async function save() {
    saving = true;
    error = null;
    try {
      const saved = indexer ? await indexersApi.update(indexer.id, form()) : await indexersApi.add(form());
      onsaved(saved);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      saving = false;
    }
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
    <label class="flex items-start gap-2 text-sm">
      <input type="checkbox" class="mt-0.5" bind:checked={trusted} />
      <span>
        {t('indexers.fields.trusted')}
        <span class="block text-xs text-subtle">{t('indexers.fields.trustedHelp')}</span>
      </span>
    </label>
    <label class="flex items-center gap-2 text-sm">
      <input type="checkbox" bind:checked={enabled} />
      {t('indexers.fields.enabled')}
    </label>

    {#if testResult}
      <p class={['flex items-center gap-2 text-sm', testResult.ok ? 'text-success' : 'text-danger']}>
        <Icon name={testResult.ok ? 'check' : 'alert'} size={15} />
        {testResult.ok
          ? t('indexers.testOk', { server: testResult.serverTitle ?? 'Torznab' })
          : translateError(testResult.code, testResult.message ?? '', testResult.detail)}
      </p>
    {/if}
    {#if error}
      <p class="text-sm text-danger">{error}</p>
    {/if}
  </form>
  {#snippet footer()}
    <button class="btn mr-auto" onclick={test} disabled={testing || url.trim() === ''}>
      {#if testing}<Spinner size={14} />{:else}<Icon name="flask" size={15} />{/if}
      {t('common.test')}
    </button>
    <button class="btn" onclick={onclose}>{t('common.cancel')}</button>
    <button class="btn btn-primary" type="submit" form="indexer-form" disabled={saving}>
      {#if saving}<Spinner size={14} class="text-accent-fg" />{/if}
      {t('common.save')}
    </button>
  {/snippet}
</Modal>
