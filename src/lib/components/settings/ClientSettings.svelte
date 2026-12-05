<script lang="ts">
  import { onMount } from 'svelte';

  import { clientApi } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  let url = $state('http://localhost:8080');
  let username = $state('');
  let password = $state('');
  let hasPassword = $state(false);
  let category = $state('gamedweller');
  let loaded = $state(false);
  let busy = $state<'test' | 'save' | null>(null);
  let result = $state<{ ok: boolean; text: string } | null>(null);

  onMount(async () => {
    try {
      const settings = await clientApi.get();
      if (settings.url) url = settings.url;
      username = settings.username ?? '';
      hasPassword = settings.hasPassword;
      category = settings.category;
    } finally {
      loaded = true;
    }
  });

  const typedPassword = () => (password === '' ? null : password);

  async function test() {
    busy = 'test';
    result = null;
    try {
      const info = await clientApi.test(url, username || null, typedPassword());
      result = { ok: true, text: t('client.testOk', { version: info.version, api: info.apiVersion }) };
    } catch (error) {
      result = { ok: false, text: errorMessage(error) };
    } finally {
      busy = null;
    }
  }

  async function save() {
    busy = 'save';
    result = null;
    try {
      const saved = await clientApi.save(url, username || null, typedPassword());
      hasPassword = saved.hasPassword;
      password = '';
      notify('success', t('client.saved'));
    } catch (error) {
      result = { ok: false, text: errorMessage(error) };
    } finally {
      busy = null;
    }
  }
</script>

<section class="card space-y-5 p-6">
  <div>
    <h2 class="text-base font-semibold">qBittorrent</h2>
    <p class="mt-1 text-sm text-muted">{t('client.description')}</p>
  </div>

  {#if !loaded}
    <Spinner size={18} />
  {:else}
    <div>
      <label class="label" for="client-url">{t('client.url')}</label>
      <input id="client-url" class="input font-mono" bind:value={url} />
      <p class="mt-1 text-xs text-subtle">{t('client.urlHelp')}</p>
    </div>
    <div class="grid grid-cols-2 gap-4">
      <div>
        <label class="label" for="client-user">{t('client.username')}</label>
        <input id="client-user" class="input" bind:value={username} autocomplete="off" />
      </div>
      <div>
        <label class="label" for="client-password">{t('client.password')}</label>
        <input
          id="client-password"
          class="input"
          type="password"
          bind:value={password}
          autocomplete="off"
          placeholder={hasPassword ? t('indexers.fields.apiKeyStored') : ''}
        />
      </div>
    </div>
    <div>
      <span class="label">{t('client.category')}</span>
      <span class="chip font-mono">{category}</span>
      <p class="mt-1 text-xs text-subtle">{t('client.categoryHelp')}</p>
    </div>

    {#if result}
      <p class={['flex items-center gap-2 text-sm', result.ok ? 'text-success' : 'text-danger']}>
        <Icon name={result.ok ? 'check' : 'alert'} size={15} />
        {result.text}
      </p>
    {/if}

    <div class="flex gap-2">
      <button class="btn" onclick={test} disabled={busy !== null || url.trim() === ''}>
        {#if busy === 'test'}<Spinner size={14} />{:else}<Icon name="flask" size={15} />{/if}
        {t('common.test')}
      </button>
      <button class="btn btn-primary" onclick={save} disabled={busy !== null || url.trim() === ''}>
        {#if busy === 'save'}<Spinner size={14} class="text-accent-fg" />{/if}
        {t('common.save')}
      </button>
    </div>
    <p class="text-xs text-subtle">{t('services.secretsNote')}</p>
  {/if}
</section>
