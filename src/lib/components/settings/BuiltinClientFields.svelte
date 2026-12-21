<script lang="ts">
  import type { BuiltinSettings } from '$lib/api';
  import Toggle from '$lib/components/Toggle.svelte';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    settings: BuiltinSettings;
    /** Account of the proxy. */
    username: string;
    password: string;
    storedPassword: boolean;
    onchange: () => void;
  }

  let {
    settings = $bindable(),
    username = $bindable(),
    password = $bindable(),
    storedPassword,
    onchange,
  }: Props = $props();

  type NumberKey = 'downloadLimit' | 'uploadLimit' | 'ratioLimit';

  /** An empty field means no limit. */
  function typed(event: Event): number | null {
    const value = (event.currentTarget as HTMLInputElement).valueAsNumber;
    return Number.isFinite(value) && value > 0 ? value : null;
  }

  function setLimit(key: NumberKey, event: Event) {
    const value = typed(event);
    settings[key] = value === null || key === 'ratioLimit' ? value : Math.round(value);
    onchange();
  }

  function setHours(event: Event) {
    const hours = typed(event);
    settings.seedMinutes = hours === null ? null : Math.round(hours * 60);
    onchange();
  }

  function setPort(event: Event) {
    const port = typed(event);
    if (port !== null && port <= 65535) settings.listenPort = Math.round(port);
    onchange();
  }
</script>

{#snippet limit(key: NumberKey, label: string, step: string)}
  <div>
    <label class="label" for="builtin-{key}">{label}</label>
    <input
      id="builtin-{key}"
      class="input"
      type="number"
      min="0"
      {step}
      value={settings[key] ?? ''}
      placeholder={t('client.builtin.noLimit')}
      onchange={(event) => setLimit(key, event)}
    />
  </div>
{/snippet}

<div class="grid grid-cols-2 gap-4">
  {@render limit('downloadLimit', t('client.builtin.downloadLimit'), '100')}
  {@render limit('uploadLimit', t('client.builtin.uploadLimit'), '100')}
  {@render limit('ratioLimit', t('client.builtin.ratioLimit'), '0.1')}
  <div>
    <label class="label" for="builtin-seed">{t('client.builtin.seedHours')}</label>
    <input
      id="builtin-seed"
      class="input"
      type="number"
      min="0"
      step="1"
      value={settings.seedMinutes === null ? '' : settings.seedMinutes / 60}
      placeholder={t('client.builtin.noLimit')}
      onchange={setHours}
    />
  </div>
  <div>
    <label class="label" for="builtin-port">{t('client.builtin.port')}</label>
    <input
      id="builtin-port"
      class="input font-mono"
      type="number"
      min="1"
      max="65535"
      value={settings.listenPort}
      onchange={setPort}
    />
  </div>
  <div class="flex items-center gap-3 pt-5">
    <Toggle
      checked={settings.upnp}
      label={t('client.builtin.upnp')}
      onchange={(checked) => {
        settings.upnp = checked;
        onchange();
      }}
    />
    <span class="text-sm">{t('client.builtin.upnp')}</span>
  </div>
</div>

<fieldset class="space-y-3 rounded-lg border border-line p-4">
  <legend class="label px-1">{t('client.builtin.proxy')}</legend>
  <input
    class="input font-mono"
    aria-label={t('client.builtin.proxy')}
    value={settings.proxy ?? ''}
    placeholder="127.0.0.1:1080"
    oninput={(event) => {
      settings.proxy = event.currentTarget.value.trim() || null;
      onchange();
    }}
  />
  <p class="text-xs text-subtle">{t('client.builtin.proxyHelp')}</p>
  {#if settings.proxy}
    <div class="grid grid-cols-2 gap-4">
      <div>
        <label class="label" for="proxy-user">
          {t('client.username')} <span class="font-normal text-subtle">({t('client.optional')})</span>
        </label>
        <input id="proxy-user" class="input" bind:value={username} oninput={onchange} autocomplete="off" />
      </div>
      <div>
        <label class="label" for="proxy-password">{t('client.password')}</label>
        <input
          id="proxy-password"
          class="input"
          type="password"
          bind:value={password}
          oninput={onchange}
          autocomplete="off"
          placeholder={storedPassword ? t('indexers.fields.apiKeyStored') : ''}
        />
      </div>
    </div>
  {/if}
</fieldset>
