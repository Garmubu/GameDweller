<script lang="ts">
  import type { Snippet } from 'svelte';

  import type { BuiltinSettings } from '$lib/api';
  import CheckField from '$lib/components/CheckField.svelte';
  import Field from '$lib/components/Field.svelte';
  import { t } from '$lib/i18n/index.svelte';

  interface Props {
    settings: BuiltinSettings;
    /** Only the port (first-launch assistant). */
    embedded: boolean;
    /** Account of the proxy. */
    credentials: Snippet;
    onchange: () => void;
  }

  let { settings = $bindable(), embedded, credentials, onchange }: Props = $props();

  type LimitKey = 'downloadLimit' | 'uploadLimit';

  /** Zero, a negative number or an empty field means no limit. */
  function typed(event: Event): number | null {
    const value = (event.currentTarget as HTMLInputElement).valueAsNumber;
    return Number.isFinite(value) && value > 0 ? value : null;
  }

  function whole(event: Event): number | null {
    const value = typed(event);
    return value === null ? null : Math.round(value);
  }

  function setPort(event: Event) {
    const port = whole(event);
    if (port !== null && port <= 65535) settings.listenPort = port;
    onchange();
  }
</script>

{#snippet limit(key: LimitKey, label: string)}
  <Field id="builtin-{key}" {label} hint={t('client.builtin.noLimit')}>
    <input
      id="builtin-{key}"
      class="input"
      type="number"
      min="0"
      step="100"
      value={settings[key] ?? 0}
      onchange={(event) => {
        settings[key] = whole(event);
        onchange();
      }}
    />
  </Field>
{/snippet}

<Field id="builtin-port" label={t('client.builtin.port')} hint={t('client.builtin.portHelp')}>
  <input
    id="builtin-port"
    class="input"
    type="number"
    min="1"
    max="65535"
    value={settings.listenPort}
    onchange={setPort}
  />
</Field>
{#if !embedded}
  {@render limit('downloadLimit', t('client.builtin.downloadLimit'))}
  {@render limit('uploadLimit', t('client.builtin.uploadLimit'))}
  <Field label={t('client.builtin.seeding')} hint={t('client.builtin.seedingHelp')}>
    <div class="flex gap-2.5">
      <input
        class="input"
        type="number"
        step="0.1"
        aria-label={t('client.builtin.ratio')}
        title={t('client.builtin.ratio')}
        value={settings.ratioLimit ?? -1}
        onchange={(event) => {
          settings.ratioLimit = typed(event);
          onchange();
        }}
      />
      <input
        class="input"
        type="number"
        aria-label={t('client.builtin.minutes')}
        title={t('client.builtin.minutes')}
        value={settings.seedMinutes ?? -1}
        onchange={(event) => {
          settings.seedMinutes = whole(event);
          onchange();
        }}
      />
    </div>
  </Field>
  <Field id="builtin-proxy" label={t('client.builtin.proxy')} hint={t('client.builtin.proxyHelp')}>
    <input
      id="builtin-proxy"
      class="input"
      value={settings.proxy ?? ''}
      placeholder="127.0.0.1:1080"
      oninput={(event) => {
        settings.proxy = event.currentTarget.value.trim() || null;
        onchange();
      }}
    />
  </Field>
  {#if settings.proxy}{@render credentials()}{/if}
  <div class="col-span-2">
    <CheckField bind:checked={settings.upnp} label={t('client.builtin.upnp')} {onchange} />
  </div>
{/if}
