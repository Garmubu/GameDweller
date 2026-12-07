<script lang="ts">
  import {
    type CatalogForm,
    type DefinitionInfo,
    type DefinitionSetting,
    definitionsApi,
    type Indexer,
    indexersApi,
    type IndexerTestResult,
  } from '$lib/api';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { failedTest } from '$lib/utils/catalog';
  import { errorMessage } from '$lib/utils/errors';

  import DefinitionChips from './DefinitionChips.svelte';
  import IndexerFormFooter from './IndexerFormFooter.svelte';
  import IndexerOptions from './IndexerOptions.svelte';
  import IndexerTestLine from './IndexerTestLine.svelte';

  interface Props {
    open: boolean;
    /** Definition of a new site, ignored when `indexer` is set. */
    definitionId: string | null;
    /** Site to edit, or `null` to add one. */
    indexer: Indexer | null;
    onclose: () => void;
    onsaved: (indexer: Indexer) => void;
  }

  let { open, definitionId, indexer, onclose, onsaved }: Props = $props();

  /** Categories offered for a site: PC games by default. */
  const CATEGORIES = [
    [4050, 'catalog.categories.pcGames'],
    [4000, 'catalog.categories.pc'],
    [1000, 'catalog.categories.console'],
  ] as const;

  let definition = $state<DefinitionInfo | null>(null);
  let loadError = $state<string | null>(null);
  let name = $state('');
  let url = $state('');
  let values = $state<Record<string, string>>({});
  let categories = $state<number[]>([4050]);
  let priority = $state(25);
  let trusted = $state(false);
  let enabled = $state(true);
  let saving = $state(false);
  let testing = $state(false);
  let testResult = $state<IndexerTestResult | null>(null);
  let error = $state<string | null>(null);

  const id = $derived(indexer?.definitionId ?? definitionId);

  async function load(definitionToLoad: string) {
    definition = null;
    loadError = null;
    try {
      const info = await definitionsApi.get(definitionToLoad);
      definition = info;
      name = indexer?.name ?? info.name;
      url = indexer?.url ?? '';
      const initial: Record<string, string> = {};
      for (const setting of info.settings) {
        if (isInfo(setting)) continue;
        const stored = indexer?.settings[setting.name];
        if (isSecret(setting)) {
          initial[setting.name] = '';
        } else if (setting.type === 'multi-select') {
          initial[setting.name] = stored ?? (setting.defaults ?? []).join(',');
        } else {
          initial[setting.name] = stored ?? setting.default ?? '';
        }
      }
      values = initial;
    } catch (err) {
      loadError = errorMessage(err);
    }
  }

  $effect(() => {
    if (!open || !id) return;
    categories = indexer?.categories ?? [4050];
    priority = indexer?.priority ?? 25;
    trusted = indexer?.trusted ?? false;
    enabled = indexer?.enabled ?? true;
    testResult = null;
    error = null;
    void load(id);
  });

  const SECRET_NAMES = [
    'password',
    'pass',
    'apikey',
    'api_key',
    'cookie',
    'passkey',
    'rsskey',
    'pin',
    '2facode',
    '2fa_code',
    'alt2fatoken',
    'staffpass',
    'passan',
    'csrf_token',
    'token',
  ];

  function isSecret(setting: DefinitionSetting): boolean {
    return setting.type === 'password' || SECRET_NAMES.includes(setting.name.toLowerCase());
  }

  function isInfo(setting: DefinitionSetting): boolean {
    return setting.type.startsWith('info');
  }

  function stored(setting: DefinitionSetting): boolean {
    return indexer?.secretFields.includes(setting.name) ?? false;
  }

  /** Help texts of the definitions may hold HTML: shown as plain text. */
  function plain(text: string): string {
    return text.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim();
  }

  function toggleCategory(category: number, checked: boolean) {
    categories = checked ? [...new Set([...categories, category])] : categories.filter((c) => c !== category);
  }

  function multiValues(setting: DefinitionSetting): string[] {
    return (values[setting.name] ?? '').split(',').filter(Boolean);
  }

  function toggleMulti(setting: DefinitionSetting, option: string, checked: boolean) {
    const current = multiValues(setting).filter((value) => value !== option);
    values[setting.name] = (checked ? [...current, option] : current).join(',');
  }

  function host(link: string): string {
    return link.replace(/^https?:\/\//, '').replace(/\/$/, '');
  }

  function form(): CatalogForm {
    let address = url.trim();
    if (address && !/^https?:\/\//i.test(address)) address = `https://${address}`;
    if (definition && address === definition.links[0]) address = '';
    return {
      definitionId: id ?? '',
      name: name.trim(),
      url: address,
      settings: { ...values },
      categories,
      priority: Number(priority),
      enabled,
      trusted,
    };
  }

  async function test() {
    testing = true;
    testResult = null;
    try {
      testResult = await indexersApi.testCatalogForm(indexer?.id ?? null, form());
    } catch (err) {
      testResult = failedTest(err);
    } finally {
      testing = false;
    }
  }

  async function save() {
    saving = true;
    error = null;
    try {
      const saved = indexer
        ? await indexersApi.updateCatalog(indexer.id, form())
        : await indexersApi.addCatalog(form());
      onsaved(saved);
    } catch (err) {
      error = errorMessage(err);
    } finally {
      saving = false;
    }
  }
</script>

<Modal {open} {onclose} title={definition?.name ?? t('catalog.configure')} size="max-w-2xl">
  {#if loadError}
    <p class="px-5 py-6 text-sm text-danger">{loadError}</p>
  {:else if !definition}
    <div class="flex justify-center px-5 py-10"><Spinner size={22} /></div>
  {:else}
    <form
      id="site-form"
      class="max-h-[65vh] space-y-4 overflow-y-auto px-5 py-4"
      onsubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      {#if definition.description}
        <p class="text-sm text-muted">{definition.description}</p>
      {/if}
      <div class="flex flex-wrap gap-1">
        <DefinitionChips {definition} />
      </div>
      {#if definition.captcha}
        <p class="rounded-lg border border-warning/40 bg-warning/10 px-3 py-2 text-sm">{t('catalog.captcha')}</p>
      {/if}
      {#if definition.type === 'private'}
        <p class="text-xs text-subtle">{t('catalog.privateHint')}</p>
      {/if}

      <div>
        <label class="label" for="site-name">{t('catalog.displayName')}</label>
        <input id="site-name" class="input" bind:value={name} required />
      </div>
      <div>
        <label class="label" for="site-url">{t('catalog.address')}</label>
        <input
          id="site-url"
          class="input font-mono"
          bind:value={url}
          list="site-links"
          placeholder={definition.links[0]}
          autocomplete="off"
        />
        <datalist id="site-links">
          {#each definition.links as link (link)}<option value={link}></option>{/each}
        </datalist>
        <p class="mt-1 text-xs text-subtle">
          {t('catalog.mirrors')}
          {#each definition.links as link, index (link)}
            {#if index > 0}·{/if}
            <button type="button" class="text-accent hover:underline" onclick={() => (url = link)}>{host(link)}</button>
          {/each}
          {t('catalog.mirrorsHint')}
        </p>
      </div>

      {#each definition.settings as setting (setting.name)}
        {#if isInfo(setting)}
          <div class="rounded-lg border border-line bg-elevated px-3 py-2 text-xs text-muted">
            {#if setting.label}<div class="mb-0.5 font-semibold text-fg">{plain(setting.label)}</div>{/if}
            {plain(setting.default ?? '')}
          </div>
        {:else if setting.type === 'checkbox'}
          <label class="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={['true', '1', 'on'].includes((values[setting.name] ?? '').toLowerCase())}
              onchange={(event) => (values[setting.name] = String(event.currentTarget.checked))}
            />
            {setting.label || setting.name}
          </label>
        {:else if setting.type === 'select'}
          <div>
            <label class="label" for={`setting-${setting.name}`}>{setting.label || setting.name}</label>
            <select id={`setting-${setting.name}`} class="input" bind:value={values[setting.name]}>
              {#each setting.options ?? [] as [value, label] (value)}
                <option {value}>{label}</option>
              {/each}
            </select>
          </div>
        {:else if setting.type === 'multi-select'}
          <div>
            <p class="label">{setting.label || setting.name}</p>
            <div class="grid grid-cols-2 gap-1">
              {#each setting.options ?? [] as [value, label] (value)}
                <label class="flex items-center gap-2 text-sm">
                  <input
                    type="checkbox"
                    checked={multiValues(setting).includes(value)}
                    onchange={(event) => toggleMulti(setting, value, event.currentTarget.checked)}
                  />
                  {label}
                </label>
              {/each}
            </div>
          </div>
        {:else}
          <div>
            <label class="label" for={`setting-${setting.name}`}>{setting.label || setting.name}</label>
            <input
              id={`setting-${setting.name}`}
              class="input"
              type={isSecret(setting) ? 'password' : 'text'}
              bind:value={values[setting.name]}
              autocomplete="off"
              placeholder={isSecret(setting) && stored(setting) ? t('catalog.secretStored') : ''}
            />
          </div>
        {/if}
      {/each}

      <div>
        <p class="label">{t('indexers.fields.categories')}</p>
        <div class="flex flex-wrap gap-4">
          {#each CATEGORIES as [category, key] (category)}
            <label class="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={categories.includes(category)}
                onchange={(event) => toggleCategory(category, event.currentTarget.checked)}
              />
              {t(key)}
            </label>
          {/each}
        </div>
      </div>
      <div>
        <label class="label" for="site-priority">{t('indexers.fields.priority')}</label>
        <input id="site-priority" class="input w-32" type="number" min="1" max="50" bind:value={priority} />
        <p class="mt-1 text-xs text-subtle">{t('indexers.fields.priorityHelp')}</p>
      </div>
      <IndexerOptions bind:trusted bind:enabled />

      <IndexerTestLine result={testResult} kind="cardigann" />
      {#if error}
        <p class="text-sm text-danger">{error}</p>
      {/if}
    </form>
  {/if}
  {#snippet footer()}
    <IndexerFormFooter
      form="site-form"
      {testing}
      {saving}
      canTest={definition !== null}
      canSave={definition !== null}
      ontest={test}
      oncancel={onclose}
    />
  {/snippet}
</Modal>
