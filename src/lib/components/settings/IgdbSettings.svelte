<script lang="ts">
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { onMount } from 'svelte';

  import { servicesApi } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';

  const TWITCH_CONSOLE = 'https://dev.twitch.tv/console/apps/create';

  let configured = $state<boolean | null>(null);
  let clientId = $state('');
  let clientSecret = $state('');
  let busy = $state<'test' | 'save' | 'clear' | null>(null);
  let testResult = $state<{ ok: boolean; message: string } | null>(null);

  const canSubmit = $derived(clientId.trim() !== '' && clientSecret.trim() !== '' && busy === null);

  onMount(async () => {
    try {
      configured = (await servicesApi.igdbStatus()).configured;
    } catch {
      configured = false;
    }
  });

  async function test() {
    busy = 'test';
    testResult = null;
    try {
      await servicesApi.igdbTest(clientId, clientSecret);
      testResult = { ok: true, message: t('services.igdb.testOk') };
    } catch (error) {
      testResult = { ok: false, message: errorMessage(error) };
    } finally {
      busy = null;
    }
  }

  async function save() {
    busy = 'save';
    testResult = null;
    try {
      configured = (await servicesApi.igdbSave(clientId, clientSecret)).configured;
      clientId = '';
      clientSecret = '';
      notify('success', t('services.igdb.saved'));
    } catch (error) {
      testResult = { ok: false, message: errorMessage(error) };
    } finally {
      busy = null;
    }
  }

  async function clear() {
    busy = 'clear';
    try {
      configured = (await servicesApi.igdbClear()).configured;
      notify('success', t('services.igdb.cleared'));
    } catch (error) {
      notify('error', errorMessage(error));
    } finally {
      busy = null;
    }
  }
</script>

<section class="card space-y-5 p-6">
  <div class="flex items-start justify-between gap-4">
    <div>
      <h2 class="text-base font-semibold">IGDB</h2>
      <p class="mt-1 text-sm text-muted">{t('services.igdb.description')}</p>
    </div>
    {#if configured === null}
      <Spinner size={16} />
    {:else if configured}
      <span class="inline-flex items-center gap-1.5 rounded-full bg-success/15 px-2.5 py-1 text-xs font-semibold text-success">
        <Icon name="check" size={13} />{t('services.igdb.configured')}
      </span>
    {:else}
      <span class="chip">{t('services.igdb.notConfigured')}</span>
    {/if}
  </div>

  <ol class="list-decimal space-y-1.5 pl-5 text-sm text-muted">
    <li>{t('services.igdb.step1')}</li>
    <li>
      {t('services.igdb.step2')}
      <button class="ml-1 inline-flex items-center gap-1 text-accent hover:underline" onclick={() => openUrl(TWITCH_CONSOLE)}>
        dev.twitch.tv <Icon name="external" size={12} />
      </button>
    </li>
    <li>{t('services.igdb.step3')}</li>
    <li>{t('services.igdb.step4')}</li>
  </ol>

  <div class="grid grid-cols-2 gap-4">
    <div>
      <label class="label" for="igdb-client-id">Client ID</label>
      <input id="igdb-client-id" class="input font-mono" bind:value={clientId} autocomplete="off" spellcheck="false" />
    </div>
    <div>
      <label class="label" for="igdb-client-secret">Client Secret</label>
      <input
        id="igdb-client-secret"
        class="input font-mono"
        type="password"
        bind:value={clientSecret}
        autocomplete="off"
      />
    </div>
  </div>

  {#if testResult}
    <p class={['flex items-center gap-2 text-sm', testResult.ok ? 'text-success' : 'text-danger']}>
      <Icon name={testResult.ok ? 'check' : 'alert'} size={15} />
      {testResult.message}
    </p>
  {/if}

  <div class="flex flex-wrap items-center gap-2">
    <button class="btn" onclick={test} disabled={!canSubmit}>
      {#if busy === 'test'}<Spinner size={14} />{:else}<Icon name="flask" size={15} />{/if}
      {t('common.test')}
    </button>
    <button class="btn btn-primary" onclick={save} disabled={!canSubmit}>
      {#if busy === 'save'}<Spinner size={14} class="text-accent-fg" />{/if}
      {t('services.igdb.save')}
    </button>
    {#if configured}
      <button class="btn btn-ghost text-danger" onclick={clear} disabled={busy !== null}>
        <Icon name="trash" size={15} />
        {t('services.igdb.clear')}
      </button>
    {/if}
  </div>
  <p class="text-xs text-subtle">{t('services.secretsNote')}</p>
</section>
