<script lang="ts">
  import { open as openFolder } from '@tauri-apps/plugin-dialog';

  import type { InstalledPreview, InstallerKind } from '$lib/api';
  import Icon from '$lib/components/Icon.svelte';
  import { getLocale, t } from '$lib/i18n/index.svelte';
  import { formatBytes } from '$lib/utils/format';
  import { needsVersionConfirmation } from '$lib/utils/installs';

  /** What a release does to the installed version of its game, in the installation window. */
  interface Props {
    installed: InstalledPreview;
    /** What was found in the release; null when nothing suits. */
    kind: InstallerKind | null;
    /** Folder of the game. */
    target: string;
    /** Folder of the game chosen for the files. */
    destination: string | null;
    withoutCopy: boolean;
    confirmVersion: boolean;
    /** The user says whether the release goes over the game or replaces it. */
    onscope: (overGame: boolean) => void;
    ondestination: (folder: string | null) => void;
  }

  let {
    installed,
    kind,
    target,
    destination,
    withoutCopy = $bindable(),
    confirmVersion = $bindable(),
    onscope,
    ondestination,
  }: Props = $props();

  const unknown = $derived(t('install.versionUnknown'));
  const size = $derived(formatBytes(installed.gameSize, getLocale()));

  /** A setup program puts the files where it wants. */
  const placesFiles = $derived(kind === null || ['portable', 'zip', 'seven_zip', 'rar', 'iso'].includes(kind));
  const destinationText = $derived.by(() => {
    if (destination) return t('update.destination', { path: destination });
    return t(kind === null ? 'update.destinationNone' : 'update.destinationFound');
  });

  async function chooseFolder() {
    const picked = await openFolder({ defaultPath: target, multiple: false, directory: true });
    if (typeof picked === 'string') ondestination(picked);
  }
</script>

<fieldset class="space-y-2">
  <legend class="label">{t('update.scope')}</legend>
  {#if installed.undecided}
    <p class="rounded-lg bg-warning/10 px-3 py-2 text-warning">{t('dlc.undecided')}</p>
  {/if}
  {#each [true, false] as over (over)}
    <label class="flex items-start gap-2">
      <input
        type="radio"
        name="install-scope"
        checked={!installed.undecided && installed.overGame === over}
        onchange={() => onscope(over)}
        class="mt-1"
      />
      <span>
        <span class="font-medium">{t(over ? 'update.over' : 'update.replace')}</span>
        <span class="block text-xs text-muted">{t(over ? 'update.overHelp' : 'update.replaceHelp')}</span>
      </span>
    </label>
  {/each}
</fieldset>

{#if !installed.undecided}
  <p>
    {t('update.versions', {
      installed: installed.version ?? unknown,
      release: installed.releaseVersion ?? unknown,
    })}
  </p>

  {#if needsVersionConfirmation(installed)}
    <div class="rounded-lg bg-warning/10 px-3 py-2 text-warning">
      {#if installed.wrongBase}
        <p>{t('update.wrongBase', { needed: installed.wrongBase, installed: installed.version ?? unknown })}</p>
      {:else}
        <p>{t('update.notNewer')}</p>
      {/if}
      <label class="mt-2 flex items-center gap-2">
        <input type="checkbox" bind:checked={confirmVersion} />
        {t('update.confirmVersion')}
      </label>
    </div>
  {:else if installed.overGame && !installed.dlc && installed.relation === 'unknown'}
    <p class="rounded-lg bg-elevated px-3 py-2 text-muted">{t('update.unknownVersion')}</p>
  {/if}

  {#if installed.overGame}
    {#if installed.files !== null}
      <p class="text-muted">{t('update.files', { count: installed.files, replaced: installed.replaced })}</p>
    {/if}
    {#if placesFiles}
      <div class="flex min-w-0 items-center gap-2 text-muted">
        <span class="min-w-0 truncate" title={destination}>{destinationText}</span>
        <button class="btn btn-sm shrink-0" onclick={chooseFolder}>
          <Icon name="folder" size={14} />
          {t('update.chooseDestination')}
        </button>
      </div>
    {/if}
    {#if installed.mayCopy}
      <div class={['rounded-lg px-3 py-2', installed.roomForCopy ? 'bg-elevated text-muted' : 'bg-warning/10 text-warning']}>
        <p>{t(installed.roomForCopy ? 'update.copy' : 'update.noRoomForCopy', { size })}</p>
        <label class="mt-2 flex items-center gap-2">
          <input type="checkbox" bind:checked={withoutCopy} />
          {t('update.withoutCopy')}
        </label>
      </div>
    {/if}
  {/if}
{/if}
