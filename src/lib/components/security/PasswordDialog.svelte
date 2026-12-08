<script lang="ts">
  import { downloadsApi } from '$lib/api';
  import Modal from '$lib/components/Modal.svelte';
  import Spinner from '$lib/components/Spinner.svelte';
  import { t } from '$lib/i18n/index.svelte';
  import { errorMessage } from '$lib/utils/errors';

  interface Props {
    open: boolean;
    downloadId: number;
    onclose: () => void;
    /** The password is right: the extracted files were analysed. */
    onunlocked: () => void;
  }

  let { open, downloadId, onclose, onunlocked }: Props = $props();

  let password = $state('');
  let checking = $state(false);
  let error = $state<string | null>(null);
  /** Text of the note giving the password, read when the window opens. */
  let note = $state<string | null>(null);
  let noteShown = $state(false);

  $effect(() => {
    if (open) {
      password = '';
      error = null;
      note = null;
      noteShown = false;
      void loadNote(downloadId);
    }
  });

  async function loadNote(id: number) {
    try {
      note = await downloadsApi.passwordNote(id);
    } catch {
      // No note to offer: the password is typed without it.
      note = null;
    }
  }

  async function check() {
    if (!password) return;
    checking = true;
    error = null;
    try {
      await downloadsApi.unlock(downloadId, password);
      password = '';
      onunlocked();
      onclose();
    } catch (err) {
      // A wrong password can be typed again, without limit.
      error = errorMessage(err);
    } finally {
      checking = false;
    }
  }
</script>

<Modal {open} title={t('protection.title')} onclose={() => !checking && onclose()}>
  <div class="space-y-3 p-5 text-sm">
    <p class="rounded-lg bg-warning/10 px-3 py-2 text-xs text-warning">{t('protection.help')}</p>
    <p class="text-xs text-muted">{t('protection.analysisHelp')}</p>
    {#if note !== null}
      {#if noteShown}
        <pre class="max-h-40 overflow-auto rounded-lg bg-elevated p-2 text-xs whitespace-pre-wrap">{note}</pre>
      {:else}
        <button class="btn btn-sm" onclick={() => (noteShown = true)}>{t('protection.openNote')}</button>
      {/if}
    {/if}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void check();
      }}
    >
      <label class="label" for="archive-password">{t('protection.password')}</label>
      <input
        id="archive-password"
        class="input font-mono"
        type="password"
        autocomplete="off"
        bind:value={password}
        disabled={checking}
      />
      {#if error}<p class="mt-1 text-xs text-danger">{error}</p>{/if}
    </form>
    {#if checking}
      <p class="flex items-center gap-2 text-xs text-muted"><Spinner size={14} />{t('protection.checking')}</p>
    {/if}
  </div>
  {#snippet footer()}
    <button class="btn" onclick={onclose} disabled={checking}>{t('common.cancel')}</button>
    <button class="btn btn-primary" onclick={check} disabled={checking || !password}>{t('protection.unlock')}</button>
  {/snippet}
</Modal>
