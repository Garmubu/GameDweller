<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';

  import { settingsApi } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    /** Folder typed or chosen (empty: the default folder). */
    value: string;
    /** Default folder, shown as a hint when the field is empty. */
    placeholder?: string;
    /** Called with the folder once it was checked (`error` is null when it is accepted). */
    onchecked?: (folder: string, error: string | null) => void;
  }

  let { value = $bindable(), placeholder = '', onchecked }: Props = $props();

  let error = $state<string | null>(null);
  let checking = 0;

  /** Checks the folder as GameDweller will (system folders, downloads, data…). */
  export async function check(): Promise<boolean> {
    const folder = value.trim() || placeholder;
    const id = ++checking;
    try {
      await settingsApi.checkFolder(folder);
      if (id === checking) error = null;
    } catch (err) {
      if (id === checking) error = errorMessage(err);
    }
    onchecked?.(folder, error);
    return error === null;
  }

  async function browse() {
    const selected = await open({ directory: true, multiple: false, defaultPath: value || placeholder || undefined });
    if (typeof selected === 'string') {
      value = selected;
      await check();
    }
  }
</script>

<div>
  <div class="flex gap-2">
    <input
      id="games-folder"
      class={['input font-mono', error ? 'border-danger' : '']}
      bind:value
      {placeholder}
      onchange={() => void check()}
      aria-invalid={error !== null}
    />
    <button class="btn" type="button" onclick={browse}>
      <Icon name="folder" size={16} />
      {t('common.browse')}
    </button>
  </div>
  {#if error}
    <p class="mt-1.5 flex items-center gap-1.5 text-xs text-danger">
      <Icon name="alert" size={13} />
      {error}
    </p>
  {/if}
</div>
