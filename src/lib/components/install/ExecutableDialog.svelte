<script lang="ts">
  import { open as openFile } from '@tauri-apps/plugin-dialog';

  import { type ExeSelection, installApi, type InstallationView } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { notify } from '$lib/stores/toasts.svelte';
  import { errorMessage } from '$lib/utils/errors';
  import { formatBytes } from '$lib/utils/format';

  interface Props {
    open: boolean;
    installation: InstallationView;
    onclose: () => void;
    onsaved: () => void;
  }

  let { open, installation, onclose, onsaved }: Props = $props();

  let selection = $state<ExeSelection | null>(null);
  let chosen = $state<string | null>(null);
  let args = $state('');
  let saving = $state(false);
  let loadError = $state<string | null>(null);

  $effect(() => {
    if (open) {
      void load();
    }
  });

  async function load() {
    selection = null;
    loadError = null;
    chosen = installation.executable;
    args = installation.arguments ?? '';
    try {
      selection = await installApi.executables(installation.gameId);
      if (!chosen && selection.candidates.length > 0) {
        chosen = selection.candidates[0]?.relative ?? null;
      }
    } catch (err) {
      loadError = errorMessage(err);
    }
  }

  async function browse() {
    const picked = await openFile({
      defaultPath: installation.path,
      multiple: false,
      directory: false,
      filters: [{ name: t('install.programs'), extensions: ['exe'] }],
    });
    if (typeof picked === 'string') {
      chosen = picked;
    }
  }

  async function save() {
    if (!chosen) return;
    saving = true;
    try {
      await installApi.setExecutable(installation.gameId, chosen, args.trim() === '' ? null : args.trim());
      notify('success', t('install.executableSaved'));
      onsaved();
      onclose();
    } catch (err) {
      notify('error', errorMessage(err));
    } finally {
      saving = false;
    }
  }

  const isCustom = $derived(
    chosen !== null && selection !== null && !selection.candidates.some((candidate) => candidate.relative === chosen),
  );
</script>

<Modal {open} title={t('install.chooseExecutable')} size="max-w-2xl" {onclose}>
  <div class="space-y-4 text-sm">
    {#if selection?.ambiguous}
      <p class="rounded-lg bg-accent/10 px-3 py-2 text-accent-strong">{t('install.ambiguous')}</p>
    {/if}
    {#if loadError}
      <p class="rounded-lg bg-danger/10 px-3 py-2 text-danger">{loadError}</p>
    {:else if !selection}
      <div class="flex justify-center py-6"><Spinner size={20} /></div>
    {:else if selection.candidates.length === 0}
      <p class="text-muted">{t('install.noExecutables')}</p>
    {:else}
      <ul class="max-h-72 space-y-1 overflow-y-auto pr-1">
        {#each selection.candidates as candidate, index (candidate.relative)}
          <li>
            <label
              class={[
                'flex cursor-pointer items-center gap-3 rounded-lg border px-3 py-2',
                chosen === candidate.relative ? 'border-accent bg-accent/10' : 'border-line hover:bg-hover',
              ]}
            >
              <input type="radio" value={candidate.relative} bind:group={chosen} />
              <span class="min-w-0 flex-1 truncate font-mono text-xs" title={candidate.relative}>
                {candidate.relative}
              </span>
              {#if index === 0 && !selection.ambiguous}
                <span class="chip text-accent-strong">{t('install.recommended')}</span>
              {/if}
              <span class="shrink-0 text-xs text-muted">{formatBytes(candidate.size, getLocale())}</span>
            </label>
          </li>
        {/each}
      </ul>
    {/if}

    <div class="flex items-center gap-2">
      <button class="btn btn-sm" onclick={browse}>
        <Icon name="folder" size={14} />
        {t('common.browse')}
      </button>
      {#if isCustom && chosen}
        <span class="min-w-0 truncate font-mono text-xs text-muted" title={chosen}>{chosen}</span>
      {/if}
    </div>

    <div>
      <label class="label" for="exe-arguments">{t('install.arguments')}</label>
      <input id="exe-arguments" class="input font-mono" bind:value={args} placeholder="-windowed" />
      <p class="mt-1 text-xs text-muted">{t('install.argumentsHelp')}</p>
    </div>
  </div>

  {#snippet footer()}
    <button class="btn btn-ghost" onclick={onclose}>{t('common.cancel')}</button>
    <button class="btn btn-primary" disabled={!chosen || saving} onclick={save}>
      {#if saving}<Spinner size={14} />{/if}
      {t('common.save')}
    </button>
  {/snippet}
</Modal>
