<script lang="ts">
  import { type Indexer, type IndexerForm, indexersApi } from '$lib/api';
  import CheckField from '$lib/components/CheckField.svelte';
  import Field from '$lib/components/Field.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import { t } from '$lib/i18n/index.svelte';

  import { IndexerFormState } from './formState.svelte';
  import IndexerFormFooter from './IndexerFormFooter.svelte';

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
  const status = new IndexerFormState();

  const imported = $derived(indexer?.source === 'prowlarr');

  $effect(() => {
    if (!open) return;
    name = indexer?.name ?? 'Torznab';
    url = indexer?.url ?? '';
    apiKey = '';
    categories = (indexer?.categories ?? [4050]).join(', ');
    priority = indexer?.priority ?? 25;
    trusted = indexer?.trusted ?? false;
    privateTracker = indexer?.private ?? false;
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
      enabled: indexer?.enabled ?? true,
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

<Modal {open} {onclose} title={t('catalog.torznab')} size="max-w-[760px]">
  <form
    id="indexer-form"
    class="space-y-4 px-5 py-5"
    onsubmit={(event) => {
      event.preventDefault();
      void save();
    }}
  >
    <p class="text-sm text-muted">{t(imported ? 'indexers.importedHelp' : 'indexers.torznabIntro')}</p>
    <Field id="indexer-name" label={t('indexers.fields.name')}>
      <input id="indexer-name" class="input" bind:value={name} required />
    </Field>
    <Field id="indexer-url" label={t('indexers.fields.url')} hint={t('indexers.fields.urlHelp')}>
      <input
        id="indexer-url"
        class="input"
        bind:value={url}
        placeholder="http://127.0.0.1:9117/api/v2.0/indexers/xxx/results/torznab/"
        required
      />
    </Field>
    <Field id="indexer-key" label={t('indexers.fields.apiKey')}>
      <input
        id="indexer-key"
        class="input"
        type="password"
        bind:value={apiKey}
        autocomplete="off"
        placeholder={indexer?.hasApiKey ? t('indexers.fields.apiKeyStored') : ''}
      />
    </Field>
    <Field
      id="indexer-categories"
      label={t('indexers.fields.categories')}
      hint={t('indexers.fields.categoriesHelp')}
    >
      <input id="indexer-categories" class="input" bind:value={categories} />
    </Field>
    <Field id="indexer-priority" label={t('indexers.fields.priority')} hint={t('indexers.fields.priorityHelp')}>
      <input id="indexer-priority" class="input" type="number" min="1" max="50" bind:value={priority} />
    </Field>
    <CheckField
      bind:checked={privateTracker}
      label={t('indexers.fields.private')}
      hint={t('indexers.fields.privateHelp')}
    />
    <CheckField bind:checked={trusted} label={t('indexers.fields.trusted')} hint={t('indexers.fields.trustedHelp')} />
  </form>
  {#snippet footer()}
    <IndexerFormFooter form="indexer-form" kind="torznab" {status} ready={url.trim() !== ''} ontest={test} />
  {/snippet}
</Modal>
