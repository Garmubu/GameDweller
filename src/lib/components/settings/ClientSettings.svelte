<script lang="ts">
  import { onMount } from 'svelte';

  import { open } from '@tauri-apps/plugin-dialog';

  import {
    type ClientDescription,
    type ClientForm,
    type ClientKind,
    type ClientSettings,
    clientApi,
  } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    /** Without its card and title (first-launch assistant). */
    embedded?: boolean;
    onsaved?: (settings: ClientSettings) => void;
    /** Called after each test, and with `false` when the form changes. */
    ontested?: (ok: boolean) => void;
    /** Shows the "Save" button (the assistant saves when it moves on). */
    showSave?: boolean;
  }

  let { embedded = false, onsaved, ontested, showSave = true }: Props = $props();

  let kinds = $state<ClientDescription[]>([]);
  let kind = $state<ClientKind>('qbittorrent');
  let url = $state('');
  let username = $state('');
  let password = $state('');
  let hasPassword = $state(false);
  let category = $state('gamedweller');
  let savePath = $state('');
  /** Kind of the saved client: its stored password only applies to it. */
  let savedKind = $state<ClientKind | null>(null);
  let loaded = $state(false);
  let busy = $state<'test' | 'save' | null>(null);
  let result = $state<{ ok: boolean; text: string; warnings: string[] } | null>(null);

  const current = $derived(kinds.find((item) => item.kind === kind) ?? null);
  const storedPassword = $derived(hasPassword && savedKind === kind);

  onMount(async () => {
    try {
      const [list, settings] = await Promise.all([clientApi.kinds(), clientApi.get()]);
      kinds = list;
      kind = settings.kind;
      url = settings.url ?? list.find((item) => item.kind === settings.kind)?.defaultUrl ?? '';
      username = settings.username ?? '';
      hasPassword = settings.hasPassword;
      category = settings.category;
      savePath = settings.savePath ?? '';
      savedKind = settings.configured ? settings.kind : null;
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
    } finally {
      loaded = true;
    }
  });

  function changed() {
    result = null;
    ontested?.(false);
  }

  function choose(next: ClientDescription) {
    if (next.kind === kind) return;
    // Keep an address typed by the user; replace the default address of the previous client.
    if (url.trim() === '' || kinds.some((item) => item.defaultUrl === url.trim())) {
      url = next.defaultUrl;
    }
    kind = next.kind;
    if (next.kind !== savedKind) {
      // Default password of the Deluge web interface.
      password = next.kind === 'deluge' ? 'deluge' : '';
    }
    changed();
  }

  function form(): ClientForm {
    const typed = password === '' ? (storedPassword ? null : '') : password;
    return {
      kind,
      url: url.trim(),
      username: current?.username === 'none' ? null : username.trim() || null,
      password: typed,
      category: category.trim(),
      savePath: current?.savePath ? savePath.trim() || null : null,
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
        text: t('client.testOk', { name: info.name, version: info.version }),
        warnings: info.warnings.map((code) => t(`client.warnings.${code}`)),
      };
      ontested?.(true);
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
      ontested?.(false);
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
      password = '';
      notify('success', t('client.saved'));
      onsaved?.(saved);
      return true;
    } catch (error) {
      result = { ok: false, text: errorMessage(error), warnings: [] };
      return false;
    } finally {
      busy = null;
    }
  }
</script>

<section class={embedded ? 'space-y-5' : 'card space-y-5 p-6'}>
  {#if !embedded}
    <div>
      <h2 class="text-base font-semibold">{t('settings.tabs.client')}</h2>
      <p class="mt-1 text-sm text-muted">{t('client.description')}</p>
    </div>
  {/if}

  {#if !loaded}
    <Spinner size={18} />
  {:else}
    <div class="grid grid-cols-2 gap-2 sm:grid-cols-4" role="radiogroup" aria-label={t('client.choose')}>
      {#each kinds as item (item.kind)}
        <button
          type="button"
          role="radio"
          aria-checked={item.kind === kind}
          class={[
            'rounded-xl border px-3 py-3 text-left text-sm font-semibold transition',
            item.kind === kind
              ? 'border-accent bg-accent/10 text-fg ring-1 ring-accent'
              : 'border-line bg-elevated text-muted hover:border-accent/50 hover:text-fg',
          ]}
          onclick={() => choose(item)}
        >
          {item.name}
          {#if item.kind === savedKind}
            <span class="mt-0.5 block text-[11px] font-normal text-subtle">{t('client.current')}</span>
          {/if}
        </button>
      {/each}
    </div>

    {#if current}
      <p class="flex gap-2 rounded-lg border border-line bg-elevated px-3 py-2.5 text-sm">
        <Icon name="info" size={15} class="mt-0.5 shrink-0 text-info" />
        <span>{t(`client.help.${current.kind}`)}</span>
      </p>

      <div>
        <label class="label" for="client-url">{t('client.url')}</label>
        <input id="client-url" class="input font-mono" bind:value={url} oninput={changed} />
        <p class="mt-1 text-xs text-subtle">{t('client.urlHelp', { url: current.defaultUrl })}</p>
      </div>

      <div class={current.username === 'none' ? '' : 'grid grid-cols-2 gap-4'}>
        {#if current.username !== 'none'}
          <div>
            <label class="label" for="client-user">
              {t('client.username')}
              {#if current.username === 'optional'}<span class="font-normal text-subtle">({t('client.optional')})</span
                >{/if}
            </label>
            <input id="client-user" class="input" bind:value={username} oninput={changed} autocomplete="off" />
          </div>
        {/if}
        <div>
          <label class="label" for="client-password">{t('client.password')}</label>
          <input
            id="client-password"
            class="input"
            type="password"
            bind:value={password}
            oninput={changed}
            autocomplete="off"
            placeholder={storedPassword ? t('indexers.fields.apiKeyStored') : ''}
          />
        </div>
      </div>

      <div class="grid grid-cols-2 gap-4">
        <div>
          <label class="label" for="client-category">{t(`client.categoryLabel.${current.kind}`)}</label>
          <input id="client-category" class="input font-mono" bind:value={category} oninput={changed} />
          <p class="mt-1 text-xs text-subtle">{t(`client.categoryHelp.${current.kind}`)}</p>
        </div>
        {#if current.savePath}
          <div>
            <label class="label" for="client-save-path">{t('client.savePath')}</label>
            <div class="flex gap-2">
              <input id="client-save-path" class="input font-mono" bind:value={savePath} oninput={changed} />
              <button class="btn" type="button" onclick={browse}>{t('common.browse')}</button>
            </div>
            <p class="mt-1 text-xs text-subtle">{t('client.savePathHelp')}</p>
          </div>
        {/if}
      </div>

      {#if !current.stopsAfterMetadata}
        <p class="flex gap-2 text-xs text-muted">
          <Icon name="alert" size={14} class="mt-0.5 shrink-0 text-warning" />
          <span>
            {t('client.magnetNote', { name: current.name })}
            {#if current.kind === 'utorrent'}{t('client.utorrentNote')}{/if}
          </span>
        </p>
      {/if}
    {/if}

    {#if result}
      <div class="space-y-1">
        <p class={['flex items-center gap-2 text-sm', result.ok ? 'text-success' : 'text-danger']}>
          <Icon name={result.ok ? 'check' : 'alert'} size={15} />
          {result.text}
        </p>
        {#each result.warnings as warning (warning)}
          <p class="flex items-center gap-2 text-sm text-warning">
            <Icon name="alert" size={15} />
            {warning}
          </p>
        {/each}
      </div>
    {/if}

    <div class="flex gap-2">
      <button class="btn" onclick={test} disabled={busy !== null || url.trim() === ''}>
        {#if busy === 'test'}<Spinner size={14} />{:else}<Icon name="flask" size={15} />{/if}
        {t('common.test')}
      </button>
      {#if showSave}
        <button class="btn btn-primary" onclick={save} disabled={busy !== null || url.trim() === ''}>
          {#if busy === 'save'}<Spinner size={14} class="text-accent-fg" />{/if}
          {t('common.save')}
        </button>
      {/if}
    </div>
    <p class="text-xs text-subtle">{t('services.secretsNote')}</p>
  {/if}
</section>
