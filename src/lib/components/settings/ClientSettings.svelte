<script lang="ts">
  import { onMount } from 'svelte';

  import { open } from '@tauri-apps/plugin-dialog';

  import {
    type BuiltinSettings,
    type ClientDescription,
    type ClientForm,
    type ClientKind,
    type ClientSettings,
    clientApi,
  } from '$lib/api';
  import Field from '$lib/components/Field.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import BuiltinClientFields from '$lib/components/settings/BuiltinClientFields.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    /** Short form of the first-launch assistant: what the connection needs, without the
     * card nor the "Save" button (the assistant saves when it moves on). */
    embedded?: boolean;
    onsaved?: () => void;
  }

  let { embedded = false, onsaved }: Props = $props();

  let kinds = $state<ClientDescription[]>([]);
  let kind = $state<ClientKind>('qbittorrent');
  let url = $state('');
  let username = $state('');
  let password = $state('');
  let hasPassword = $state(false);
  let category = $state('gamedweller');
  let savePath = $state('');
  let builtin = $state<BuiltinSettings>({
    listenPort: 51421,
    upnp: false,
    downloadLimit: null,
    uploadLimit: null,
    ratioLimit: 1,
    seedMinutes: null,
    proxy: null,
  });
  /** Downloads in progress left with the previous client. */
  let elsewhere = $state(0);
  /** Kind of the saved client: its stored password only applies to it. */
  let savedKind = $state<ClientKind | null>(null);
  let loaded = $state(false);
  let busy = $state<'test' | 'save' | null>(null);
  let result = $state<{ ok: boolean; text: string; warnings: string[] } | null>(null);

  const current = $derived(kinds.find((item) => item.kind === kind) ?? null);
  const storedPassword = $derived(hasPassword && savedKind === kind);

  /** Fills the form with the saved settings of a kind of client, or its defaults. */
  function fill(settings: ClientSettings) {
    kind = settings.kind;
    url = settings.url ?? kinds.find((item) => item.kind === settings.kind)?.defaultUrl ?? '';
    username = settings.username ?? '';
    // Default password of the Deluge web interface.
    password = !settings.configured && settings.kind === 'deluge' ? 'deluge' : '';
    hasPassword = settings.hasPassword;
    category = settings.category;
    savePath = settings.savePath ?? '';
    builtin = settings.builtin;
    savedKind = settings.configured ? settings.kind : savedKind;
  }

  onMount(async () => {
    try {
      const [list, settings] = await Promise.all([clientApi.kinds(), clientApi.get()]);
      kinds = list;
      elsewhere = settings.elsewhere;
      fill(settings);
      // the chosen client, not the last one looked at
      savedKind = settings.configured ? settings.kind : null;
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
    } finally {
      loaded = true;
    }
  });

  function changed() {
    result = null;
  }

  async function choose(next: ClientDescription) {
    if (next.kind === kind) return;
    const chosen = savedKind;
    try {
      fill(await clientApi.get(next.kind));
      savedKind = chosen;
      changed();
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
    }
  }

  const integrated = $derived(kind === 'builtin');
  const incomplete = $derived(integrated ? savePath.trim() === '' : url.trim() === '');

  function form(): ClientForm {
    const stored = integrated ? hasPassword : storedPassword;
    const typed = password === '' ? (stored ? null : '') : password;
    return {
      kind,
      url: url.trim(),
      username: current?.username === 'none' && !integrated ? null : username.trim() || null,
      password: typed,
      category: category.trim(),
      savePath: current?.savePath ? savePath.trim() || null : null,
      builtin,
    };
  }

  async function browse() {
    const selected = await open({ directory: true, multiple: false, defaultPath: savePath || undefined });
    if (typeof selected === 'string') {
      savePath = selected;
      changed();
    }
  }

  async function test() {
    busy = 'test';
    result = null;
    try {
      const info = await clientApi.test(form());
      result = {
        ok: true,
        text: `✓ ${info.name} ${info.version}`,
        warnings: info.warnings.map((code) => t(`client.warnings.${code}`)),
      };
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
    } finally {
      busy = null;
    }
  }

  /** Saves the form; `false` when it was refused. */
  export async function save(): Promise<boolean> {
    busy = 'save';
    try {
      const saved = await clientApi.save(form());
      hasPassword = saved.hasPassword;
      savedKind = saved.kind;
      elsewhere = saved.elsewhere;
      password = '';
      if (!embedded) notify('success', t('client.saved'));
      onsaved?.();
      return true;
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
      return false;
    } finally {
      busy = null;
    }
  }
</script>

{#snippet folderField()}
  <Field
    id="client-save-path"
    label={t(integrated ? 'client.savePath' : 'client.savePathOptional')}
    hint={integrated
      ? t('client.builtin.savePathHelp')
      : t('client.savePathHelp', { name: current?.name ?? '' })}
  >
    <div class="flex gap-2.5">
      <input id="client-save-path" class="input" bind:value={savePath} oninput={changed} />
      <button class="btn" type="button" onclick={browse} aria-label={t('common.browse')} title={t('common.browse')}>
        <Icon name="folder" size={16} />
      </button>
    </div>
  </Field>
{/snippet}

{#snippet credentials()}
  {#if integrated || current?.username !== 'none'}
    <Field id="client-user" label={t('client.username')}>
      <input id="client-user" class="input" bind:value={username} oninput={changed} autocomplete="off" />
    </Field>
  {/if}
  <Field
    id="client-password"
    label={t('client.password')}
    hint={kind === 'deluge' ? t('client.defaultValue', { value: 'deluge' }) : undefined}
  >
    <input
      id="client-password"
      class="input"
      type="password"
      bind:value={password}
      oninput={changed}
      autocomplete="off"
      placeholder={(integrated ? hasPassword : storedPassword) ? t('indexers.fields.apiKeyStored') : ''}
    />
  </Field>
{/snippet}

<section class={embedded ? '' : 'card p-6'}>
  {#if !embedded}
    <h2 class="text-lg font-semibold">{t('client.choose')}</h2>
    <p class="mt-1 mb-3.5 text-sm text-muted">{t('client.description')}</p>
  {/if}

  {#if !loaded}
    <Spinner size={18} />
  {:else}
    <div class="choice" role="radiogroup" aria-label={t('client.choose')}>
      {#each kinds as item (item.kind)}
        <button
          type="button"
          role="radio"
          aria-checked={item.kind === kind}
          class="btn choice-item"
          onclick={() => choose(item)}
        >
          {item.kind === 'builtin' ? t('client.builtin.name') : item.name}
        </button>
      {/each}
    </div>

    {#if current}
      <p class="callout my-3">
        {#if integrated}<span class="tag tag-warning mr-1">{t('client.builtin.beta')}</span>{/if}
        {t(`client.help.${current.kind}`)}
      </p>

      <div class="grid grid-cols-2 gap-x-4.5 gap-y-4">
        {#if integrated}
          {@render folderField()}
          <BuiltinClientFields bind:settings={builtin} {embedded} {credentials} onchange={changed} />
        {:else}
          <Field id="client-url" label={t('client.url')} hint={t('client.defaultValue', { value: current.defaultUrl })}>
            <input id="client-url" class="input" bind:value={url} oninput={changed} />
          </Field>
          {#if !embedded}
            <Field
              id="client-category"
              label={t(`client.categoryLabel.${current.kind}`)}
              hint={t(`client.categoryHelp.${current.kind}`)}
            >
              <input id="client-category" class="input" bind:value={category} oninput={changed} />
            </Field>
          {/if}
          {@render credentials()}
          {#if !embedded && current.savePath}
            {@render folderField()}
          {/if}
        {/if}
      </div>

      {#if !embedded && !current.stopsAfterMetadata}
        <p class="callout callout-warning mt-4">
          {t('client.magnetNote', { name: current.name })}
          {#if current.kind === 'utorrent'}{t('client.utorrentNote')}{/if}
        </p>
      {/if}
    {/if}

    {#if elsewhere > 0}
      <p class="callout callout-warning mt-4">{t('client.elsewhere', { count: elsewhere })}</p>
    {/if}

    <div class="mt-4 flex items-center gap-3">
      <button class="btn" type="button" onclick={test} disabled={busy !== null || incomplete}>
        {t(integrated ? 'common.test' : 'client.testConnection')}
      </button>
      <div class="min-w-0 flex-1 text-sm" role="status">
        {#if busy === 'test'}
          <Spinner size={16} />
        {:else if result}
          <span class={result.ok ? 'text-success' : 'text-danger'}>{result.text}</span>
          {#each result.warnings as warning (warning)}
            <span class="text-warning">{warning}</span>
          {/each}
        {/if}
      </div>
      {#if !embedded}
        <button class="btn btn-primary" type="button" onclick={save} disabled={busy !== null || incomplete}>
          {#if busy === 'save'}<Spinner size={14} class="text-accent-fg" />{/if}
          {t('common.save')}
        </button>
      {/if}
    </div>
    {#if !embedded}<p class="mt-3 text-xs text-muted">{t('services.secretsNote')}</p>{/if}
  {/if}
</section>
