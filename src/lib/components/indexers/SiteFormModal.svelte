<script lang="ts">
  import {
    type CatalogForm,
    type DefinitionInfo,
    type DefinitionSetting,
    definitionsApi,
    type Indexer,
    indexersApi,
  } from '$lib/api';
  import CheckField from '$lib/components/CheckField.svelte';
  import Field from '$lib/components/Field.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { siteHost } from '$lib/utils/catalog';
  import { errorMessage } from '$lib/utils/errors';

  import DefinitionChips from './DefinitionChips.svelte';
  import { IndexerFormState } from './formState.svelte';
  import IndexerFormFooter from './IndexerFormFooter.svelte';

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
  const status = new IndexerFormState();

  const id = $derived(indexer?.definitionId ?? definitionId);

  async function load(definitionToLoad: string) {
    definition = null;
    loadError = null;
    try {
      const info = await definitionsApi.get(definitionToLoad);
      definition = info;
      name = indexer?.name ?? info.name;
      url = indexer?.url || (info.links[0] ?? '');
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
    status.reset();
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
      enabled: indexer?.enabled ?? true,
      trusted,
    };
  }

  function test() {
    return status.test(() => indexersApi.testCatalogForm(indexer?.id ?? null, form()));
  }

  function save() {
    return status.save(
      () => (indexer ? indexersApi.updateCatalog(indexer.id, form()) : indexersApi.addCatalog(form())),
      onsaved,
    );
  }
</script>

{#snippet option(label: string, checked: boolean, onchange: (checked: boolean) => void)}
  <label class="flex items-center gap-3 text-sm font-semibold">
    <input type="checkbox" {checked} onchange={(event) => onchange(event.currentTarget.checked)} />
    {label}
  </label>
{/snippet}

<Modal {open} {onclose} title={definition?.name ?? t('catalog.configure')} size="max-w-[760px]">
  {#if loadError}
    <p class="px-5 py-6 text-sm text-danger">{loadError}</p>
  {:else if !definition}
    <div class="flex justify-center px-5 py-10"><Spinner size={22} /></div>
  {:else}
    <form
      id="site-form"
      class="space-y-4 px-5 py-5"
      onsubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      {#if definition.description}
        <p class="text-sm text-muted">{definition.description}</p>
      {/if}
      <div class="flex flex-wrap gap-2">
        <DefinitionChips {definition} />
      </div>
      {#if definition.captcha}
        <p class="callout callout-warning">{t('catalog.captcha')}</p>
      {/if}

      <Field id="site-name" label={t('catalog.displayName')}>
        <input id="site-name" class="input" bind:value={name} required />
      </Field>
      <div>
        <Field id="site-url" label={t('catalog.address')}>
          <input id="site-url" class="input" bind:value={url} list="site-links" autocomplete="off" />
        </Field>
        <datalist id="site-links">
          {#each definition.links as link (link)}<option value={link}></option>{/each}
        </datalist>
        <p class="mt-1.5 text-xs text-muted">
          {t('catalog.mirrors')}
          {#each definition.links as link, index (link)}
            {#if index > 0}<span class="mx-1">·</span>{/if}<button
              type="button"
              class="text-accent hover:underline"
              onclick={() => (url = link)}>{siteHost(link)}</button
            >{/each}.
          {t('catalog.mirrorsHint')}
        </p>
      </div>

      {#each definition.settings as setting (setting.name)}
        {@const label = setting.label || setting.name}
        {@const id = `setting-${setting.name}`}
        {#if isInfo(setting)}
          {#if setting.label || setting.default}
            <div class="callout">
              {#if setting.label}<div class="font-semibold">{plain(setting.label)}</div>{/if}
              {plain(setting.default ?? '')}
            </div>
          {/if}
        {:else if setting.type === 'checkbox'}
          {@render option(
            label,
            ['true', '1', 'on'].includes((values[setting.name] ?? '').toLowerCase()),
            (checked) => (values[setting.name] = String(checked)),
          )}
        {:else if setting.type === 'select'}
          <Field {id} {label}>
            <select {id} class="input" bind:value={values[setting.name]}>
              {#each setting.options ?? [] as [value, name] (value)}
                <option {value}>{name}</option>
              {/each}
            </select>
          </Field>
        {:else if setting.type === 'multi-select'}
          <Field {label}>
            <div class="grid grid-cols-3 gap-3">
              {#each setting.options ?? [] as [value, name] (value)}
                {@render option(name, multiValues(setting).includes(value), (checked) =>
                  toggleMulti(setting, value, checked),
                )}
              {/each}
            </div>
          </Field>
        {:else}
          <Field {id} {label}>
            <input
              {id}
              class="input"
              type={isSecret(setting) ? 'password' : 'text'}
              bind:value={values[setting.name]}
              autocomplete="off"
              placeholder={isSecret(setting) && stored(setting) ? t('catalog.secretStored') : ''}
            />
          </Field>
        {/if}
      {/each}

      <Field label={t('indexers.fields.categories')}>
        <div class="grid grid-cols-3 gap-3">
          {#each CATEGORIES as [category, key] (category)}
            {@render option(t(key), categories.includes(category), (checked) => toggleCategory(category, checked))}
          {/each}
        </div>
      </Field>
      <Field id="site-priority" label={t('indexers.fields.priority')} hint={t('indexers.fields.priorityHelp')}>
        <input id="site-priority" class="input" type="number" min="1" max="50" bind:value={priority} />
      </Field>
      <CheckField bind:checked={trusted} label={t('indexers.fields.trusted')} hint={t('indexers.fields.trustedHelp')} />
    </form>
  {/if}
  {#snippet footer()}
    <IndexerFormFooter form="site-form" kind="cardigann" {status} ready={definition !== null} ontest={test} />
  {/snippet}
</Modal>
